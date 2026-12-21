"""Offline HLS integration checks. Run with
uv run --with 'yt-dlp==2026.12.12' python3 -B -m unittest scripts/test_download_recovery.py
"""
from __future__ import annotations

import errno
import http.server
import io
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import urllib.parse
import wave
from unittest import mock

import yt_dlp

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ingest_worker as iw

PARTS = [b"init" * 50, b"one" * 2000, b"two" * 3000, b"three" * 4000]
OWNER = b"com.yucben.mora worker scratch v1\n"


def download(root: Path, base: str, mode: str = "download") -> bytes:
    """Replace only YouTube lookup and routing, keeping the native downloader."""
    original_open = yt_dlp.YoutubeDL.urlopen

    def open_local(ydl, request):
        parsed = urllib.parse.urlsplit(request.url)
        if parsed.hostname == "cdn.googlevideo.com":
            if urllib.parse.parse_qs(parsed.query).get("sq") == ["init"]:
                request.url = base + "/0"
            else:
                request.url = base + "/" + parsed.path.split("/sq/")[1].split("/")[0]
        assert request.url.startswith(base + "/")
        return original_open(ydl, request)

    info = {
        "id": "fictclip001", "title": "Synthetic", "duration": 30,
        "extractor": "Local", "extractor_key": "Local",
        "formats": [{"format_id": "234", "ext": "m4a", "protocol": "m3u8_native",
                     "vcodec": "none", "acodec": "aac", "url": base + "/index.m3u8"}],
    }

    def lookup(ydl, *args, **kwargs):
        ydl.params.update(cachedir=False, proxy="", fixup="never")
        return ydl.process_ie_result(info, download=True)

    def convert(ffmpeg, media, wav, offset, trim):
        assert media.read_bytes() == b"".join(PARTS)
        with wave.open(str(wav), "wb") as stream:
            stream.setparams((1, 2, 16000, 0, "NONE", ""))
            stream.writeframes(bytes(32000 * (10 if mode == "short" else 30)))

    def prepare_model(progress):
        if mode == "model-failure":
            raise iw.MediaError("Model unavailable")
        if mode == "pause-model":
            (root / "paused").touch()
            time.sleep(30)
        return "model"

    with (
        tempfile.TemporaryDirectory(dir=root, ignore_cleanup_errors=True) as staging,
        mock.patch.dict(os.environ, MORA_IMPORT_TEMP=str(root)),
        mock.patch.object(yt_dlp.YoutubeDL, "extract_info", lookup),
        mock.patch.object(yt_dlp.YoutubeDL, "urlopen", open_local),
    ):
        if mode == "download":
            return iw._download_source("https://youtu.be/fictclip001", "234", Path(staging)).read_bytes()
        with (
            mock.patch.object(tempfile, "tempdir", staging),
            mock.patch.object(iw, "_extract_youtube_info", return_value=info),
            mock.patch.object(iw, "_cached_thumbnail", return_value=None),
            mock.patch.object(iw, "resolve_ffmpeg_exe", return_value="synthetic"),
            mock.patch.object(iw, "_run_ffmpeg_to_wav", convert),
            mock.patch.object(iw, "packaged_model_requested", return_value=True),
            mock.patch.object(iw, "ensure_base_en_model", prepare_model),
            mock.patch.object(iw, "transcribe_recording", return_value=([iw.WordTok("Test.", 1, 2)], [])),
            mock.patch.object(iw, "segment_words_strategy_d", return_value=[
                iw.ClipSegment(1, 1000, 2000, 900, 2100, "Test.")]),
        ):
            iw.cmd_import(iw.build_parser().parse_args([
                "import", "--url", "https://youtu.be/fictclip001", "--video-id=fictclip001",
                "--title", "Example", "--clip-id", "example", "--clips-dir", str(root / "clips"),
            ]))
        return (root / "clips" / "example" / "audio.wav").read_bytes()


class DownloadRecovery(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / ".owner").write_bytes(OWNER)
        self.requests = []
        self.failures = []
        self.manifest_requests = 0
        self.manifest_failures = []
        self.revision = "A"
        self.signature = "PRIVATE1"
        self.waiting = threading.Event()
        self.release = threading.Event()

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(handler, *args):
                pass

            def do_GET(handler):
                if handler.path == "/index.m3u8":
                    self.manifest_requests += 1
                    if self.manifest_failures:
                        failure = self.manifest_failures.pop()
                        if failure == "short":
                            handler.send_response(200)
                            handler.send_header("Content-Length", "320")
                            handler.end_headers()
                            handler.wfile.write(b"x" * 20)
                        else:
                            handler.send_error(failure)
                        return
                    def url(n):
                        if n == 0:
                            return (f"https://cdn.googlevideo.com/videoplayback?id=asset&itag=234"
                                    f"&sig={self.signature}&lmt={self.revision}&sq=init")
                        return (f"https://cdn.googlevideo.com/videoplayback/id/asset/itag/234"
                                f"/sig/{self.signature}/lmt/{self.revision}/sq/{n}/file/seg.ts")
                    playlist = (f'#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXT-X-MAP:URI="{url(0)}"\n'
                                + "".join(f"#EXTINF:10,\n{url(i)}\n" for i in (1, 2, 3))
                                + "#EXT-X-ENDLIST\n")
                    body = playlist.encode()
                else:
                    index = int(handler.path[1:])
                    self.requests.append(index)
                    if index == 2 and self.failures:
                        failure = self.failures.pop()
                        if failure == "pause":
                            self.waiting.set()
                            self.release.wait(20)
                        elif failure != "disconnect":
                            handler.send_error(failure)
                        return
                    body = PARTS[index]
                handler.send_response(200)
                handler.send_header("Content-Length", str(len(body)))
                handler.end_headers()
                handler.wfile.write(body)

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.base = f"http://127.0.0.1:{server.server_port}"
        threading.Thread(target=server.serve_forever, args=(0.05,), daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        self.addCleanup(self.release.set)

    def finish(self, requested):
        self.requests.clear()
        self.failures.clear()
        self.signature = "PRIVATE2"
        self.assertEqual(download(self.root, self.base), b"".join(PARTS))
        self.assertEqual(self.requests, requested)

    def fail_download(self):
        self.failures = [503] * 5
        with self.assertRaisesRegex(iw.MediaError, "HTTP 503"):
            download(self.root, self.base)
        self.assertEqual(self.requests, [0, 1, 2, 2, 2])
        cache, = self.root.glob("resume-*/fragments.bin")
        self.assertNotIn(self.signature.encode(), cache.read_bytes())
        return cache

    def test_limited_retries_then_resume_after_new_signature(self):
        cache = self.fail_download()
        self.assertEqual(self.manifest_requests, 1)
        self.finish([2, 3])
        self.assertFalse(cache.exists())

    def test_incomplete_read_reports_network_error(self):
        from yt_dlp.networking.exceptions import IncompleteRead
        original = yt_dlp.YoutubeDL.urlopen
        attempts = []

        def short_read(ydl, request):
            if request.url == self.base + "/2":
                attempts.append(request.url)
                raise IncompleteRead(20, 300)
            return original(ydl, request)

        with mock.patch.object(yt_dlp.YoutubeDL, "urlopen", short_read):
            with self.assertRaisesRegex(iw.MediaError, "network error"):
                download(self.root, self.base)
        self.assertEqual(len(attempts), 3)
        self.assertEqual(self.manifest_requests, 1)
        self.finish([2, 3])

    def test_playlist_retry_is_limited_to_transient_errors(self):
        self.manifest_failures = ["short", 503]
        self.finish([0, 1, 2, 3])
        self.assertEqual(self.manifest_requests, 3)
        for failure, expected, count in (("short", "network error", 3), (403, "HTTP 403", 1)):
            self.manifest_requests = 0
            self.manifest_failures = [failure] * 5
            with self.assertRaisesRegex(iw.MediaError, expected):
                download(self.root, self.base)
            self.assertEqual(self.manifest_requests, count)

    def test_localized_playlist_reset_is_network_error_after_retries(self):
        from yt_dlp.networking.exceptions import TransportError

        def reset(*args):
            raise TransportError(cause=ConnectionResetError(
                "[WinError 10054] 远程主机强迫关闭了一个现有的连接。"))

        with mock.patch.object(yt_dlp.YoutubeDL, "urlopen", side_effect=reset) as request:
            with self.assertRaisesRegex(iw.MediaError, "network error"):
                download(self.root, self.base)
        self.assertEqual(request.call_count, 3)
        for cause, expected in (
            (ConnectionResetError("连接已重置"), "network error"),
            (TimeoutError("超时"), "timeout"),
            (OSError(errno.ETIMEDOUT, "超时"), "timeout"),
            (OSError(errno.ENOSPC, "空间不足"), "disk full"),
            (ConnectionResetError("HTTP 503"), "HTTP 503"),
        ):
            wrapped = TransportError("连接异常", cause=cause)
            self.assertEqual(iw._media_error_detail(wrapped), expected)

    def finish_import(self):
        self.requests.clear()
        self.signature = "PRIVATE2"
        self.assertTrue(download(self.root, self.base, "publish").startswith(b"RIFF"))
        self.assertEqual(self.requests, [])
        self.assertFalse(list(self.root.glob("resume-*/fragments.bin")))

    def test_complete_download_survives_model_failure_until_publication(self):
        with self.assertRaisesRegex(iw.MediaError, "Model unavailable"):
            download(self.root, self.base, "model-failure")
        self.finish_import()

    def test_complete_download_survives_worker_kill(self):
        proc = subprocess.Popen([sys.executable, "-B", __file__, "download", str(self.root),
                                 self.base, "pause-model"])
        try:
            deadline = time.monotonic() + 15
            while not (self.root / "paused").exists():
                self.assertIsNone(proc.poll())
                self.assertLess(time.monotonic(), deadline)
                time.sleep(0.05)
        finally:
            proc.kill()
            proc.wait(timeout=10)
        self.finish_import()

    def test_short_media_is_not_reused(self):
        with self.assertRaisesRegex(iw.MediaError, "shorter"):
            download(self.root, self.base, "short")
        self.finish([0, 1, 2, 3])

    def test_decoding_corrupt_media_discards_held_download(self):
        cache = iw._FragmentCache(self.root, "b" * 64)
        cache.restore({"dest_stream": io.BytesIO()}, 1)
        cache.append(b"damaged", 1)
        cache.close()
        result = subprocess.CompletedProcess([], 1, stderr="Invalid data found when processing input")
        with iw._hold_until_publication(), mock.patch.object(iw.subprocess, "run", return_value=result):
            iw._held_downloads.get().append(cache)
            with self.assertRaisesRegex(iw.MediaError, "ffmpeg conversion failed"):
                iw._run_ffmpeg_to_wav("synthetic", Path("source"), Path("audio"), 0, None)
        self.assertFalse(cache.path.exists())

    def test_single_transient_error_does_not_restart_media(self):
        for error in (403, 503, "disconnect"):
            with self.subTest(error=error):
                self.requests.clear()
                self.failures = [error]
                self.assertEqual(download(self.root, self.base), b"".join(PARTS))
                self.assertEqual(self.requests, [0, 1, 2, 2, 3])

    def test_connection_lost_after_retries(self):
        self.failures = ["disconnect"] * 5
        with self.assertRaisesRegex(iw.MediaError, "network error"):
            download(self.root, self.base)
        self.assertEqual(self.requests, [0, 1, 2, 2, 2])
        self.finish([2, 3])

    def test_worker_killed_mid_download(self):
        self.failures = ["pause"]
        proc = subprocess.Popen([sys.executable, "-B", __file__, "download", str(self.root), self.base])
        try:
            self.assertTrue(self.waiting.wait(15))
        finally:
            proc.kill()
            proc.wait(timeout=10)
            self.release.set()
        self.finish([2, 3])

    def test_new_media_revision_starts_over(self):
        self.fail_download()
        self.revision = "B"
        self.finish([0, 1, 2, 3])

    def test_torn_last_record_is_fetched_again(self):
        cache = self.fail_download()
        cache.write_bytes(cache.read_bytes()[:-3])
        self.finish([1, 2, 3])

    def test_corrupted_record_is_fetched_again(self):
        cache = self.fail_download()
        contents = bytearray(cache.read_bytes())
        contents[-1] ^= 1
        cache.write_bytes(contents)
        self.finish([1, 2, 3])

    def test_stale_cache_starts_over(self):
        cache = self.fail_download()
        old = time.time() - 8 * 86400
        os.utime(cache, (old, old))
        self.finish([0, 1, 2, 3])

    def test_unsafe_file_is_not_used_or_deleted(self):
        cache = self.fail_download()
        other = self.root / "unrelated"
        cache.rename(other)
        os.link(other, cache)
        self.finish([0, 1, 2, 3])
        self.assertTrue(cache.samefile(other))

    def test_discard_rechecks_file_and_ownership(self):
        for n, case in enumerate(("unmarked", "wrong-key", "truncated", "linked", "replaced", "lost-owner")):
            with self.subTest(case=case):
                cache = iw._FragmentCache(self.root, f"{n:064x}")
                cache.restore({"dest_stream": io.BytesIO()}, 1)
                cache.append(b"data", 1)
                cache.close()
                path = cache.path
                if case == "unmarked":
                    path.write_bytes(b"NOT MEDIA")
                elif case == "wrong-key":
                    path.write_bytes(b"Mora HLS v1\n" + bytes.fromhex("f" * 64))
                elif case == "truncated":
                    path.write_bytes(path.read_bytes()[:42])
                elif case == "linked":
                    os.link(path, self.root / "other")
                elif case == "replaced":
                    original = self.root / "original"
                    path.rename(original)
                    path.write_bytes(original.read_bytes())
                elif case == "lost-owner":
                    (self.root / ".owner").unlink()
                expected = path.read_bytes()
                cache.discard()
                self.assertEqual(path.read_bytes(), expected)

    def test_unmarked_scratch_root_disables_resume_only(self):
        (self.root / ".owner").unlink()
        self.failures = [503] * 5
        with self.assertRaisesRegex(iw.MediaError, "HTTP 503"):
            download(self.root, self.base)
        self.assertFalse(list(self.root.glob("resume-*")))
        self.finish([0, 1, 2, 3])

    def test_cache_full_releases_space_for_real_download(self):
        cache = iw._FragmentCache(self.root, "a" * 64)
        cache.restore({"dest_stream": io.BytesIO()}, 2)
        try:
            cache.append(b"data", 1)
            with mock.patch.object(cache.file, "write", side_effect=OSError(errno.ENOSPC, "full")):
                self.assertEqual(cache.append(b"next", 2), b"next")
            self.assertFalse(cache.path.exists())
        finally:
            cache.close()

    def test_cache_bound_to_format_source_duration_language_and_option(self):
        info = dict(id="abc", format_id="234", duration=10, language="en")
        fragments = [{"url": "https://cdn.googlevideo.com/videoplayback/id/asset/itag/234/sq/init/sig/old",
                      "decrypt_info": {"METHOD": "NONE"}}]
        key = iw._resume_key(info, fragments, False)
        self.assertIsNotNone(key)
        fragments[0]["url"] = fragments[0]["url"].replace("/old", "/new")
        self.assertEqual(iw._resume_key(info, fragments, False), key)
        for field, replacement in (("id", "xyz"), ("format_id", "233"), ("duration", 30), ("language", "es")):
            self.assertNotEqual(iw._resume_key({**info, field: replacement}, fragments, False), key)
        self.assertNotEqual(iw._resume_key(info, fragments, True), key)
        fragments[0]["decrypt_info"] = {"METHOD": "AES-128"}
        self.assertIsNone(iw._resume_key(info, fragments, False))


if __name__ == "__main__":
    if sys.argv[1:2] == ["download"]:
        download(Path(sys.argv[2]), *sys.argv[3:])
    else:
        unittest.main()
