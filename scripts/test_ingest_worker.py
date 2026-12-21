#!/usr/bin/env python3
"""
Offline unit test suite for scripts/ingest_worker.py.

Run:
  uv run --with numpy python3 -m unittest scripts/test_ingest_worker.py
"""

from __future__ import annotations

import contextlib
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import struct
import sys
import tempfile
import types
from unittest import mock
import unittest
import urllib.error
import wave

import numpy as np

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import ingest_worker as iw


def _write_test_wav(path: Path, duration_sec: float = 2.0, sr: int = 16000) -> None:
    n_frames = int(round(duration_sec * sr))
    pcm = struct.pack(f"<{n_frames}h", *([0] * n_frames))
    with wave.open(str(path), "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(sr)
        wf.writeframes(pcm)


class TestUrlValidation(unittest.TestCase):
    def test_accepts_valid_youtube_urls(self) -> None:
        valid_urls = [
            "https://www.youtube.com/watch?v=8_DemoVid42",
            "https://youtube.com/watch?v=abcDEF123_-",
            "https://m.youtube.com/watch?v=8_DemoVid42",
            "https://music.youtube.com/watch?v=8_DemoVid42",
            "https://youtu.be/8_DemoVid42",
            "https://youtu.be/8_DemoVid42?si=sharetoken",
            "https://www.youtube.com/shorts/abc123XYZ_-",
            "https://youtube.com/live/8_DemoVid42",
        ]
        for url in valid_urls:
            with self.subTest(url=url):
                self.assertEqual(iw.validate_youtube_url(url), url)

    def test_watch_url_drops_playlist_list_and_index_params(self) -> None:
        self.assertEqual(
            iw.validate_youtube_url(
                "https://www.youtube.com/watch?v=8_DemoVid42&list=PL123&index=4"
            ),
            "https://www.youtube.com/watch?v=8_DemoVid42",
        )
        self.assertEqual(
            iw.validate_youtube_url(
                "https://music.youtube.com/watch?v=8_DemoVid42&t=120s&list=RD123&index=2"
            ),
            "https://music.youtube.com/watch?v=8_DemoVid42",
        )

    def test_rejects_invalid_and_unsafe_urls(self) -> None:
        invalid_urls = [
            "",
            "http://www.youtube.com/watch?v=8_DemoVid42",
            "file:///etc/passwd",
            "https://localhost/watch?v=8_DemoVid42",
            "https://127.0.0.1/watch?v=8_DemoVid42",
            "https://vimeo.com/123456789",
            "https://youtube.com.evil.com/watch?v=8_DemoVid42",
            "https://youtube.com@evil.com/watch?v=8_DemoVid42",
            "https://www.youtube.com:8443/watch?v=8_DemoVid42",
            "https://www.youtube.com/watch?v=8_DemoVid42 extra",
            " https://www.youtube.com/watch?v=8_DemoVid42",
            "https://www.youtube.com/watch?v=8_DemoVid42\n",
            "https://www.youtube.com/",
            "https://www.youtube.com/watch",
            "https://youtu.be/",
        ]
        for url in invalid_urls:
            with self.subTest(url=url):
                with self.assertRaises(iw.ValidationError):
                    iw.validate_youtube_url(url)


class TestClipIdAndProbe(unittest.TestCase):
    def test_sanitize_and_make_suggested_clip_id(self) -> None:
        self.assertEqual(iw.sanitize_clip_id("8_DemoVid42"), "8-demovid42")
        self.assertEqual(iw.sanitize_clip_id("---Hello___World!!---"), "hello-world")
        self.assertEqual(iw.sanitize_clip_id("___"), "clip")
        self.assertEqual(
            iw.make_suggested_clip_id("8_DemoVid42", 0, 174),
            "yt-8-demovid42-0000-0254",
        )
        self.assertEqual(
            iw.make_suggested_clip_id("8_DemoVid42", 5096, 5271),
            "yt-8-demovid42-8456-8751",
        )

    def test_clip_id_length_limit_and_validation(self) -> None:
        long_vid = "A_" * 80
        suggested = iw.make_suggested_clip_id(long_vid, 0, 180)
        self.assertLessEqual(len(suggested), 96)
        self.assertTrue(suggested.endswith("-0000-0300"))
        self.assertEqual(iw.validate_clip_id(suggested), suggested)

        # Truncation right before a hyphen must not leave a trailing hyphen
        tricky = "a" * 95 + "-b"
        sanitized = iw.sanitize_clip_id(tricky, max_len=96)
        self.assertLessEqual(len(sanitized), 96)
        self.assertFalse(sanitized.endswith("-"))
        self.assertEqual(iw.validate_clip_id(sanitized), sanitized)

        for bad in ["", "../etc", "a/b", "Clip_Upper", "-leading", "trailing-", "a" * 97]:
            with self.subTest(bad=bad):
                with self.assertRaises(iw.ValidationError):
                    iw.validate_clip_id(bad)

    def test_probe_includes_the_whole_video_even_with_chapters(self) -> None:
        info = {
            "id": "8_DemoVid42",
            "title": "Software Factories with Nora Reed",
            "channel": "AI Engineering",
            "duration": 5561,
            "chapters": [
                {"title": "Deep Dive", "start_time": 174, "end_time": 600},
                {"title": "Intro", "start_time": 0, "end_time": 174},
                {"title": "Past End", "start_time": 5500, "end_time": 5900},
            ],
        }
        probe = iw.build_probe_result(info)
        self.assertEqual(probe["video_id"], "8_DemoVid42")
        self.assertEqual(probe["default_start_sec"], 0)
        self.assertEqual(probe["default_end_sec"], 5561)
        self.assertEqual(probe["suggested_clip_id"], "yt-full-" + b"8_DemoVid42".hex())
        self.assertEqual([c["start_sec"] for c in probe["chapters"]], [0, 174, 5500])
        self.assertEqual(probe["chapters"][-1]["end_sec"], 5561)

    def test_probe_ignores_short_chapter_and_rejects_too_short(self) -> None:
        info = {
            "id": "abc12345",
            "title": "Short Intro Chapter",
            "uploader": "Fallback Channel",
            "duration": 420,
            "chapters": [{"title": "Cold Open", "start_time": 0, "end_time": 15}],
        }
        probe = iw.build_probe_result(info)
        self.assertEqual(probe["channel"], "Fallback Channel")
        self.assertEqual((probe["default_start_sec"], probe["default_end_sec"]), (0, 420))

        with self.assertRaises(iw.ValidationError):
            iw.build_probe_result({"id": "short123", "title": "Tiny", "duration": 7})


class TestWholeSource(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.clips = Path(tmp.name) / "clips"
        self.info = {
            "id": "-Ab_cD12345",
            "title": "Original title",
            "channel": "Demo channel",
            "duration": 370,
            "chapters": [{"title": "Intro", "start_time": 0, "end_time": 10}],
            "thumbnail": "https://i.ytimg.com/vi/-Ab_cD12345/default.jpg",
            "formats": [{"format_id": "140", "acodec": "aac", "vcodec": "none"}],
        }

    def import_source(self, video=False, duration=370):
        def download(url, fmt, tmp, keep_video):
            self.assertEqual(url, "https://www.youtube.com/watch?v=-Ab_cD12345")
            self.assertEqual(keep_video, video)
            self.assertEqual("bestvideo" in fmt, video)
            path = tmp / ("source.mp4" if video else "source.m4a")
            path.write_bytes(b"test media")
            return path

        def convert(ffmpeg, media, wav, offset, trim):
            self.assertEqual((offset, trim), (0, None))
            with wave.open(str(wav), "wb") as out:
                out.setparams((1, 2, 16000, 0, "NONE", ""))
                for _ in range(duration):
                    out.writeframesraw(bytes(32000))

        args = iw.build_parser().parse_args([
            "import", "--url", "https://youtu.be/-Ab_cD12345?t=57",
            "--video-id=-Ab_cD12345", "--clip-id", "example", "--title", "My title",
            "--clips-dir", str(self.clips), *(["--keep-video"] if video else []),
        ])
        with (
            mock.patch.object(iw, "_extract_youtube_info", return_value=self.info),
            mock.patch.object(iw, "_download_source", side_effect=download),
            mock.patch.object(iw, "resolve_ffmpeg_exe", return_value="ffmpeg"),
            mock.patch.object(iw, "_run_ffmpeg_to_wav", side_effect=convert),
            mock.patch.object(iw.urllib.request, "urlopen", return_value=io.BytesIO(bytes.fromhex("ffd8ff"))),
            mock.patch.object(iw, "transcribe_wav_local", side_effect=[
                [iw.WordTok("Early.", 1, 2), iw.WordTok("Overlap.", 179.9, 180.1)],
                [iw.WordTok("Overlap.", 1.9, 2.1)],
                [iw.WordTok("Late.", 11, 12)],
            ]),
            contextlib.redirect_stderr(io.StringIO()),
        ):
            return iw.cmd_import(args)

    def test_full_audio_words_chapters_and_offline_thumbnail(self):
        meta = self.import_source()
        target = self.clips / "example"
        self.assertFalse((target / "video.mp4").exists())
        self.assertEqual(iw.verify_wav_16k_mono(target / "audio.wav"), 370000)
        detail = json.loads((target / "segments.json").read_text())
        self.assertEqual(detail["origin"], {"source_id": "youtube:-Ab_cD12345", "offset_ms": 0})
        self.assertTrue(detail["transcript_complete"])
        self.assertEqual(meta["youtube"], detail["youtube"])
        self.assertFalse(meta["youtube"]["has_video"])
        self.assertEqual(meta["youtube"]["title"], "Original title")
        self.assertEqual(meta["youtube"]["thumbnail_data"], "data:image/jpeg;base64,/9j/")
        self.assertEqual(meta["youtube"]["chapters"][0]["end_sec"], 10)
        self.assertEqual(detail["words"], [
            {"text": "Early.", "start_ms": 1000, "end_ms": 2000},
            {"text": "Overlap.", "start_ms": 179900, "end_ms": 180100},
            {"text": "Late.", "start_ms": 369000, "end_ms": 370000},
        ])
        self.assertEqual(detail["segments"][-1]["original_end_ms"], 370000)

    def test_optional_video_is_published_with_audio(self):
        self.assertTrue(self.import_source(True)["youtube"]["has_video"])
        self.assertEqual((self.clips / "example/video.mp4").read_bytes(), b"test media")

    def test_incomplete_download_and_changed_video_never_publish(self):
        with self.assertRaises(iw.MediaError):
            self.import_source(duration=300)
        self.info["id"] = "different"
        with self.assertRaises(iw.ValidationError):
            self.import_source()
        self.assertFalse((self.clips / "example").exists())

    def test_near_boundary_words_survive_drift_in_either_direction(self):
        path = self.clips.parent / "boundary.wav"
        with wave.open(str(path), "wb") as out:
            out.setparams((1, 2, 16000, 0, "NONE", ""))
            out.writeframes(bytes(185 * 32000))

        for shift in (-0.02, 0.02):
            with (
                self.subTest(shift=shift),
                mock.patch.object(iw, "transcribe_wav_local", side_effect=[
                    [iw.WordTok("Go", 179.5, 179.7),
                     iw.WordTok("go", 179.9 + shift, 180.1 + shift)],
                    [iw.WordTok("Go,", 1.5, 1.7),
                     iw.WordTok("go", 1.9 - shift, 2.1 - shift),
                     iw.WordTok("now.", 2.2, 2.4)],
                ]),
                contextlib.redirect_stderr(io.StringIO()),
            ):
                words, _ = iw.transcribe_recording(path, "mock")
                self.assertEqual([word.text for word in words], ["Go", "go", "now."])
                self.assertAlmostEqual(words[1].start, 179.9 + shift)
                self.assertAlmostEqual(words[2].end, 180.4)

    def test_overlap_distinguishes_repetitions_from_shared_words(self):
        early = iw.WordTok("go", 179.65, 179.85)
        late = iw.WordTok("go", 180.15, 180.35)
        self.assertEqual(iw.merge_word_overlap([early], [late], 180), [early, late])
        self.assertEqual(iw.merge_word_overlap([early, late], [], 180), [early, late])
        left = iw.WordTok("Go!", 179.88, 180.08)
        right = iw.WordTok("go", 179.92, 180.12)
        self.assertEqual(iw.merge_word_overlap([left], [right], 180), [left])

    def test_unique_short_word_can_drift_across_the_cut_in_either_direction(self):
        a = iw.WordTok("Go!", 180.02, 180.10)
        b = iw.WordTok("go", 179.90, 179.98)
        for first, second in ((a, b), (b, a)):
            self.assertEqual(iw.merge_word_overlap([first], [second], 180), [first])

    def test_two_hours_use_bounded_pcm_and_absolute_times(self):
        path = self.clips.parent / "test.wav"
        with wave.open(str(path), "wb") as out:
            out.setparams((1, 2, 16000, 0, "NONE", ""))
            for _ in range(120):
                out.writeframesraw(bytes(32000 * 60))

        def transcribe(samples, model):
            self.assertLessEqual(len(samples), (iw.ASR_BATCH_SEC + 4) * 16000)
            return [iw.WordTok("Here.", 122, 123)]

        with (
            mock.patch.object(iw, "transcribe_wav_local", side_effect=transcribe),
            contextlib.redirect_stderr(io.StringIO()),
        ):
            words, rms = iw.transcribe_recording(path, "mock")
        self.assertEqual(len(rms), 720000)
        self.assertEqual(words[16].start, 50 * 60)
        self.assertEqual(words[-1].start, 119 * 60)


class TestProgressiveSource(unittest.TestCase):
    def test_both_publication_orders_keep_drifting_words_and_repetitions(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "short.wav"
            _write_test_wav(path, duration_sec=10)
            for shift in (-0.06, 0.06):
                runs = [
                    [iw.WordTok("Go", 4.55, 4.75),
                     iw.WordTok("go", 4.96 + shift, 5.04 + shift)],
                    [iw.WordTok("Go,", 1.55, 1.75),
                     iw.WordTok("go", 1.96 - shift, 2.04 - shift),
                     iw.WordTok("now.", 2.2, 2.4)],
                ]
                for order in ((0, 1), (1, 0)):
                    detail = {"duration_ms": 10000, "words": []}
                    for index in order:
                        with mock.patch.object(iw, "transcribe_wav_local", return_value=runs[index]):
                            words, segments = iw._transcribe_batch(
                                path, "mock", index * 5000, (index + 1) * 5000, detail)
                        detail["words"].extend({
                            "text": w.text, "start_ms": round(w.start * 1000),
                            "end_ms": round(w.end * 1000),
                        } for w in words)
                        for segment in segments:
                            self.assertGreaterEqual(segment.original_start_ms, 0)
                            self.assertLessEqual(segment.original_end_ms, 10000)
                    result = sorted(detail["words"], key=lambda w: w["start_ms"])
                    self.assertEqual([w["text"] for w in result], ["Go", "go", "now."])

    @unittest.skipIf(os.name == "nt", "symlink creation requires Windows privileges")
    def test_resume_and_publication_reject_links(self):
        for name in ("", "segments.json", "audio.wav"):
            with self.subTest(name=name), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                target = root / "clips" / "clip"
                target.mkdir(parents=True)
                _write_test_wav(target / "audio.wav")
                original = json.dumps({"id": "clip", "youtube": {"channel": "Studio"},
                                       "duration_ms": 2000, "transcription": {"batch_ms": 1000, "completed": [0]}})
                (target / "segments.json").write_text(original)
                path = target / name
                outside = path.rename(root / "outside")
                path.symlink_to(outside)
                args = types.SimpleNamespace(clips_dir=target.parent, clip_id="clip")
                with mock.patch.object(iw, "resolve_whisper_model", return_value="unused"), \
                     mock.patch.object(iw, "transcribe_source") as worker:
                    with self.assertRaises(iw.ValidationError):
                        iw.cmd_resume(args)
                    worker.assert_not_called()
                with self.assertRaises(iw.ValidationError):
                    iw._publish_snapshot(target, {"id": "changed"})
                self.assertTrue(path.is_symlink())
                self.assertEqual((target / "segments.json").read_text(), original)
                self.assertEqual(list(target.parent.glob(".transcribing-*")), [])

    def test_interrupted_snapshot_keeps_published_text_and_checkpoint(self):
        with tempfile.TemporaryDirectory() as temp:
            target = Path(temp) / "clip"
            target.mkdir()
            old = {"transcription": {"completed": [0]}, "segments": [{"text": "Still here."}]}
            _write_test_wav(target / "audio.wav")
            (target / "segments.json").write_text(json.dumps(old))
            iw._publish_snapshot(target, old)
            with mock.patch.object(Path, "replace", side_effect=OSError("out of space")):
                with self.assertRaises(OSError):
                    iw._publish_snapshot(target, {"transcription": {"completed": [0, 1]}})
            self.assertEqual(json.loads((target / "segments.json").read_text()), old)
            self.assertEqual(list(target.parent.glob(".transcribing-*")), [])


class TestAudioTrackSelection(unittest.TestCase):
    def test_prefers_original_english_hls_over_higher_bitrate_foreign_dubs(self) -> None:
        formats = [
            {
                "format_id": "sb0",
                "ext": "mhtml",
                "vcodec": "none",
                "acodec": "none",
                "protocol": "mhtml",
            },
            {
                "format_id": "137",
                "ext": "mp4",
                "vcodec": "avc1.640028",
                "acodec": "none",
                "protocol": "https",
            },
            {
                "format_id": "251-19",
                "ext": "webm",
                "vcodec": "none",
                "acodec": "opus",
                "protocol": "https",
                "language": "id",
                "format_note": "Indonesian, medium",
                "abr": 160.0,
            },
            {
                "format_id": "140-18",
                "ext": "m4a",
                "vcodec": "none",
                "acodec": "mp4a.40.2",
                "protocol": "https",
                "language": "te",
                "format_note": "Telugu, medium",
                "abr": 128.0,
            },
            {
                "format_id": "233-20",
                "ext": "mp4",
                "vcodec": "none",
                "acodec": None,
                "protocol": "m3u8_native",
                "language": "en-US",
                "format_note": "English (US) original (default), low",
                "tbr": 48.0,
            },
            {
                "format_id": "140-20",
                "ext": "m4a",
                "vcodec": "none",
                "acodec": "mp4a.40.2",
                "protocol": "https",
                "language": "en-US",
                "format_note": "English (US) original (default), medium",
                "abr": 129.0,
            },
            {
                "format_id": "234-20",
                "ext": "mp4",
                "vcodec": "none",
                "acodec": None,
                "protocol": "m3u8_native",
                "language": "en-US",
                "format_note": "English (US) original (default), high",
                "tbr": 128.0,
            },
        ]
        chosen = iw.select_best_audio_format(formats)
        self.assertEqual(chosen["format_id"], "234-20")

    def test_falls_back_to_english_https_when_no_hls(self) -> None:
        formats = [
            {
                "format_id": "251-19",
                "ext": "webm",
                "vcodec": "none",
                "acodec": "opus",
                "protocol": "https",
                "language": "id",
                "format_note": "Indonesian, medium",
                "abr": 165.0,
            },
            {
                "format_id": "140-20",
                "ext": "m4a",
                "vcodec": "none",
                "acodec": "mp4a.40.2",
                "protocol": "https",
                "language": "en-US",
                "format_note": "English (US) original (default), medium",
                "abr": 129.0,
            },
            {
                "format_id": "251-20",
                "ext": "webm",
                "vcodec": "none",
                "acodec": "opus",
                "protocol": "https",
                "language": "en-US",
                "format_note": "English (US) original (default), medium",
                "abr": 140.0,
            },
        ]
        chosen = iw.select_best_audio_format(formats)
        self.assertEqual(chosen["format_id"], "251-20")

    def test_falls_back_cleanly_when_no_language_tags_exist(self) -> None:
        formats = [
            {
                "format_id": "140",
                "ext": "m4a",
                "vcodec": "none",
                "acodec": "mp4a.40.2",
                "protocol": "https",
                "abr": 128.0,
            },
            {
                "format_id": "251",
                "ext": "webm",
                "vcodec": "none",
                "acodec": "opus",
                "protocol": "https",
                "abr": 160.0,
            },
        ]
        chosen = iw.select_best_audio_format(formats)
        self.assertEqual(chosen["format_id"], "251")

        with self.assertRaises(iw.MediaError):
            iw.select_best_audio_format([
                {"format_id": "137", "ext": "mp4", "vcodec": "avc1", "acodec": "none"}
            ])

    def test_prefers_original_audio_track_metadata_over_dubbed_english(self) -> None:
        formats = [
            {
                "format_id": "234-10",
                "ext": "mp4",
                "vcodec": "none",
                "acodec": None,
                "protocol": "m3u8_native",
                "language": "en-GB",
                "format_note": "English (UK) auto-dubbed, high",
                "tbr": 128.0,
            },
            {
                "format_id": "234-20",
                "ext": "mp4",
                "vcodec": "none",
                "acodec": None,
                "protocol": "m3u8_native",
                "language": "en-US",
                "format_note": "English (US), high",
                "audio_track": {"audioIsDefault": True, "displayName": "English original"},
                "tbr": 128.0,
            },
        ]
        chosen = iw.select_best_audio_format(formats)
        self.assertEqual(chosen["format_id"], "234-20")


class TestHlsParsingAndPicking(unittest.TestCase):
    def test_parses_map_relative_urls_and_picks_mid_video_window(self) -> None:
        # Build a 5560s HLS manifest with 1112 x 5.0s segments and a relative init map
        lines = [
            "#EXTM3U",
            "#EXT-X-VERSION:7",
            "#EXT-X-TARGETDURATION:5",
            '#EXT-X-MAP:URI="init/audio_init.mp4"',
        ]
        for idx in range(1112):
            lines.append("#EXTINF:5.000,")
            lines.append(f"chunks/seg_{idx:04d}.ts?tok=abc")
        lines.append("#EXT-X-ENDLIST")

        base_url = "https://manifest.googlevideo.com/api/v1/stream/index.m3u8"
        playlist = iw.parse_m3u8_segments("\n".join(lines), base_url)

        self.assertEqual(
            playlist.init_url,
            "https://manifest.googlevideo.com/api/v1/stream/init/audio_init.mp4",
        )
        self.assertEqual(len(playlist.segments), 1112)
        self.assertEqual(
            playlist.segments[0].url,
            "https://manifest.googlevideo.com/api/v1/stream/chunks/seg_0000.ts?tok=abc",
        )

        # Window 5096..5271: overlaps seg_1019 (5095..5100) through seg_1054 (5270..5275) => 36 segments
        picked, trim_offset = iw.pick_hls_segments(playlist, 5096.0, 5271.0)
        self.assertEqual(len(picked), 36)
        self.assertAlmostEqual(picked[0].start_sec, 5095.0, places=3)
        self.assertAlmostEqual(picked[-1].end_sec, 5275.0, places=3)
        self.assertAlmostEqual(trim_offset, 1.0, places=3)
        self.assertIn("seg_1019.ts", picked[0].url)
        self.assertIn("seg_1054.ts", picked[-1].url)

    def test_rejects_empty_manifest_and_out_of_range_window(self) -> None:
        with self.assertRaises(iw.MediaError):
            iw.parse_m3u8_segments("#EXTM3U\n#EXT-X-ENDLIST\n", "https://example.com/a.m3u8")

        playlist = iw.parse_m3u8_segments(
            "#EXTM3U\n#EXTINF:5.0,\nseg0.ts\n#EXTINF:5.0,\nseg1.ts\n",
            "https://example.com/a.m3u8",
        )
        with self.assertRaises(iw.MediaError):
            iw.pick_hls_segments(playlist, 50.0, 80.0)


class TestSegmentationStrategyD(unittest.TestCase):
    def _make_words(
        self,
        tokens: list[str],
        start: float = 0.2,
        step: float = 0.32,
        pauses: dict[int, float] | None = None,
    ) -> list[iw.WordTok]:
        pauses = pauses or {}
        out: list[iw.WordTok] = []
        t = start
        for idx, tok in enumerate(tokens):
            dur = max(0.18, step - 0.04)
            out.append(iw.WordTok(text=tok, start=round(t, 3), end=round(t + dur, 3), prob=0.95))
            t += step + pauses.get(idx, 0.0)
        return out

    def test_splits_long_sentence_preserving_software_factory_and_avoiding_dangling_prep(self) -> None:
        tokens = [
            "We", "spent", "three", "months", "building", "an", "internal",
            "software", "factory", "for", "our", "engineering", "team,",
            "because", "our", "coding", "agents", "needed", "reliable",
            "unit", "tests", "before", "opening", "every", "pull", "request.",
        ]
        words = self._make_words(tokens, start=0.2, step=0.36, pauses={12: 0.30})
        total_sec = words[-1].end + 0.5
        audio = np.zeros(int(total_sec * 16000), dtype=np.float32)

        segs = iw.segment_words_strategy_d(audio, words, sr=16000)
        self.assertGreaterEqual(len(segs), 2)

        # Must NEVER split between "software" and "factory" or leave a dangling preposition at segment end
        for seg in segs[:-1]:
            tail = seg.text.split()[-1]
            tail_clean = iw._clean_tok(tail)
            self.assertNotEqual(tail_clean, "software")
            self.assertNotIn(tail_clean, {"for", "of", "in", "to", "with", "the", "a", "an"})

        # Full text round-trips intact and "software factory" remains together inside one segment
        self.assertTrue(any("software factory" in s.text for s in segs))
        self.assertEqual(" ".join(s.text for s in segs), " ".join(tokens))

        # Verify strict monotonic integer ms bounds
        duration_ms = int((len(audio) * 1000) // 16000)
        for idx, seg in enumerate(segs):
            self.assertEqual(seg.id, idx + 1)
            self.assertIsInstance(seg.original_start_ms, int)
            self.assertIsInstance(seg.original_end_ms, int)
            self.assertIsInstance(seg.padded_start_ms, int)
            self.assertIsInstance(seg.padded_end_ms, int)
            self.assertGreaterEqual(seg.padded_start_ms, 0)
            self.assertLessEqual(seg.padded_start_ms, seg.original_start_ms)
            self.assertLessEqual(seg.original_start_ms, seg.original_end_ms)
            self.assertLessEqual(seg.original_end_ms, seg.padded_end_ms)
            self.assertLessEqual(seg.padded_end_ms, duration_ms)
            if idx > 0:
                self.assertLessEqual(segs[idx - 1].padded_end_ms, seg.padded_start_ms)
                self.assertLessEqual(segs[idx - 1].original_end_ms, seg.original_start_ms)

    def test_merges_micro_fragment_and_normalizes_whisper_artifacts(self) -> None:
        # Micro-fragment "Right." (1 word, 0.3s) immediately follows a normal sentence with 0.2s gap
        words = [
            iw.WordTok("The", 0.20, 0.40),
            iw.WordTok("U", 0.42, 0.55),
            iw.WordTok(".S.", 0.56, 0.72),
            iw.WordTok("team", 0.75, 1.05),
            iw.WordTok("shipped", 1.10, 1.50),
            iw.WordTok("this", 1.55, 1.85),
            iw.WordTok("yesterday.", 1.90, 2.50),
            iw.WordTok("Right.", 2.70, 3.00),
            # Second sentence after a clear 1.2s pause with overlapping Whisper timestamps & hyphen/Q&A splits
            iw.WordTok("We", 4.20, 4.40),
            iw.WordTok("don", 4.42, 4.60),
            iw.WordTok("'t", 4.58, 4.72),
            iw.WordTok("skip", 4.75, 5.00),
            iw.WordTok("pre", 5.05, 5.20),
            iw.WordTok("-stream", 5.21, 5.45),
            iw.WordTok("Q", 5.48, 5.58),
            iw.WordTok("&A", 5.59, 5.75),
            iw.WordTok("anymore.", 5.80, 6.20),
        ]
        audio = np.zeros(int(6.8 * 16000), dtype=np.float32)
        segs = iw.segment_words_strategy_d(audio, words, sr=16000)

        self.assertEqual(len(segs), 2)
        self.assertEqual(segs[0].text, "The U.S. team shipped this yesterday. Right.")
        self.assertEqual(segs[1].text, "We don't skip pre-stream Q&A anymore.")
        self.assertLessEqual(segs[0].padded_end_ms, segs[1].padded_start_ms)

    def test_acoustic_valley_snap_avoids_active_speech(self) -> None:
        sr = 16000
        audio = np.zeros(int(5.0 * sr), dtype=np.float32)
        t = np.arange(len(audio), dtype=np.float32) / sr
        tone = 0.5 * np.sin(2.0 * np.pi * 440.0 * t)
        # Active speech bursts [0.50s..2.10s] and [2.50s..4.20s], silent valley in [2.10s..2.50s]
        audio[int(0.50 * sr) : int(2.10 * sr)] = tone[int(0.50 * sr) : int(2.10 * sr)]
        audio[int(2.50 * sr) : int(4.20 * sr)] = tone[int(2.50 * sr) : int(4.20 * sr)]

        words = [
            iw.WordTok("First", 0.50, 0.90),
            iw.WordTok("complete", 0.95, 1.45),
            iw.WordTok("sentence", 1.50, 1.85),
            iw.WordTok("ends.", 1.88, 2.10),
            iw.WordTok("Second", 2.50, 2.95),
            iw.WordTok("complete", 3.00, 3.55),
            iw.WordTok("sentence", 3.60, 3.90),
            iw.WordTok("follows.", 3.92, 4.20),
        ]
        segs = iw.segment_words_strategy_d(audio, words, sr=sr)
        self.assertEqual(len(segs), 2)
        # Padded boundaries around the gap land inside the silent valley [2100..2500ms]
        self.assertGreaterEqual(segs[0].padded_end_ms, 2100)
        self.assertLessEqual(segs[0].padded_end_ms, 2300)
        self.assertGreaterEqual(segs[1].padded_start_ms, 2300)
        self.assertLessEqual(segs[1].padded_start_ms, 2500)
        self.assertLessEqual(segs[0].padded_end_ms, segs[1].padded_start_ms)


class TestProperNounExtraction(unittest.TestCase):
    def test_extracts_names_acronyms_tech_terms_and_excludes_sentence_initial_ordinary_words(self) -> None:
        segments = [
            iw.ClipSegment(
                id=1,
                original_start_ms=0,
                original_end_ms=4000,
                padded_start_ms=0,
                padded_end_ms=4100,
                text="Engineers talked with Nora Reed and Liam West about Grok.",
            ),
            iw.ClipSegment(
                id=2,
                original_start_ms=4500,
                original_end_ms=8500,
                padded_start_ms=4400,
                padded_end_ms=8600,
                text="Yesterday I'm sure I've seen Monday in January using poteto, github, typescript, javascript, rust, and python.",
            ),
            iw.ClipSegment(
                id=3,
                original_start_ms=9000,
                original_end_ms=12000,
                padded_start_ms=8900,
                padded_end_ms=12100,
                text="Cats love Misty's CI/CD workflow in U.S. startups.",
            ),
        ]
        nouns = iw.extract_proper_nouns(
            segments,
            title="Building AI UI API LLM Workflows with Nora Reed",
            channel="YouTube",
        )
        lower_set = {n.lower() for n in nouns}

        for expected in (
            "nora", "reed", "liam", "west", "grok", "misty",
            "ai", "ui", "api", "llm", "ci", "cd",
            "poteto", "github", "typescript", "javascript", "rust", "python",
        ):
            self.assertIn(expected, lower_set, f"missing expected proper noun {expected!r} in {nouns}")

        for excluded in (
            "engineers", "yesterday", "cats", "i", "i'm", "i've",
            "monday", "january", "youtube", "building", "u.s", "u.s.",
        ):
            self.assertNotIn(excluded, lower_set, f"unexpected word {excluded!r} in {nouns}")

        # No case-insensitive duplicates
        self.assertEqual(len(nouns), len(lower_set))

    def test_caps_at_40_entries(self) -> None:
        names = " ".join(f"Person{i}Name" for i in range(60))
        nouns = iw.extract_proper_nouns([f"We interviewed {names}."])
        self.assertEqual(len(nouns), 40)


class TestAtomicClipWriteAndCli(unittest.TestCase):
    def test_write_clip_atomic_writes_valid_clip_and_rejects_existing(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            clips_dir = root / "clips"
            wav_src = root / "in.wav"
            _write_test_wav(wav_src, duration_sec=2.5)

            segs = [
                iw.ClipSegment(
                    id=1,
                    original_start_ms=100,
                    original_end_ms=2200,
                    padded_start_ms=0,
                    padded_end_ms=2340,
                    text="Welcome to the software factory.",
                )
            ]
            source = iw.format_source("AI Engineering", 0, 174)
            self.assertEqual(source, "YouTube · AI Engineering (00:00–02:54)")

            meta = iw.write_clip_atomic(
                clips_dir=clips_dir,
                clip_id="yt-8-demovid42-0000-0254",
                title="Software Factory Intro",
                source=source,
                kind="podcast",
                duration_ms=2500,
                proper_nouns=["Nora", "Grok"],
                segments=segs,
                wav_src_path=wav_src,
            )

            self.assertEqual(meta, {
                "id": "yt-8-demovid42-0000-0254",
                "title": "Software Factory Intro",
                "source": "YouTube · AI Engineering (00:00–02:54)",
                "kind": "podcast",
                "duration_ms": 2500,
                "segment_count": 1,
                "blindspot_count": 0,
            })

            clip_dir = clips_dir / "yt-8-demovid42-0000-0254"
            self.assertTrue((clip_dir / "audio.wav").is_file())
            self.assertEqual(iw.verify_wav_16k_mono(clip_dir / "audio.wav"), 2500)
            self.assertEqual(
                (clip_dir / "blindspots.md").read_text(encoding="utf-8"),
                "# Blind Spots — Software Factory Intro\n",
            )
            detail = json.loads((clip_dir / "segments.json").read_text(encoding="utf-8"))
            self.assertEqual(detail["id"], "yt-8-demovid42-0000-0254")
            self.assertEqual(detail["duration_ms"], 2500)
            self.assertEqual(detail["proper_nouns"], ["Nora", "Grok"])
            self.assertEqual(len(detail["segments"]), 1)
            self.assertEqual(detail["segments"][0]["id"], 1)

            # No leftover .import-* tmp dirs
            leftovers = [p.name for p in clips_dir.iterdir() if p.name.startswith(".import-")]
            self.assertEqual(leftovers, [])

            # Re-writing to existing clip dir fails cleanly without leaving .tmp dir or corrupting clip
            with self.assertRaises(iw.ClipExistsError):
                iw.write_clip_atomic(
                    clips_dir=clips_dir,
                    clip_id="yt-8-demovid42-0000-0254",
                    title="Duplicate Attempt",
                    source=source,
                    kind="podcast",
                    duration_ms=2500,
                    proper_nouns=[],
                    segments=segs,
                    wav_src_path=wav_src,
                )
            leftovers = [p.name for p in clips_dir.iterdir() if p.name.startswith(".import-")]
            self.assertEqual(leftovers, [])
            still_detail = json.loads((clip_dir / "segments.json").read_text(encoding="utf-8"))
            self.assertEqual(still_detail["title"], "Software Factory Intro")

            # Also rejects an empty pre-existing directory without overwriting it
            empty_target = clips_dir / "empty-existing"
            empty_target.mkdir()
            with self.assertRaises(iw.ClipExistsError):
                iw.write_clip_atomic(
                    clips_dir=clips_dir,
                    clip_id="empty-existing",
                    title="Should Not Overwrite",
                    source=source,
                    kind="podcast",
                    duration_ms=2500,
                    proper_nouns=[],
                    segments=segs,
                    wav_src_path=wav_src,
                )
            self.assertEqual(list(empty_target.iterdir()), [])
            leftovers = [p.name for p in clips_dir.iterdir() if p.name.startswith(".import-")]
            self.assertEqual(leftovers, [])

    def test_cli_validation_errors_exit_nonzero_with_clean_stdout(self) -> None:
        out = io.StringIO()
        err = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            rc = iw.main(["probe", "--url", "http://www.youtube.com/watch?v=8_DemoVid42"])
        self.assertEqual(rc, 1)
        self.assertEqual(out.getvalue(), "")
        self.assertIn("ERROR:", err.getvalue())

        out = io.StringIO()
        err = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            rc = iw.main([
                "import",
                "--url", "https://www.youtube.com/watch?v=8_DemoVid42",
                "--start", "10",
                "--end", "15",
                "--clip-id", "valid-clip",
                "--title", "Too Short Window",
                "--clips-dir", "/tmp",
            ])
        self.assertEqual(rc, 1)
        self.assertEqual(out.getvalue(), "")
        self.assertIn("ERROR:", err.getvalue())

    def test_write_clip_atomic_cleans_stage_dir_on_mid_write_failure(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            clips_dir = root / "clips"
            wav_src = root / "in.wav"
            _write_test_wav(wav_src, duration_sec=2.0)

            with mock.patch("os.rename", side_effect=OSError("simulated rename failure")):
                with self.assertRaises(OSError):
                    iw.write_clip_atomic(
                        clips_dir=clips_dir,
                        clip_id="failed-rename-clip",
                        title="Should Clean Temp",
                        source="YouTube · Test (00:00–00:02)",
                        kind="podcast",
                        duration_ms=2000,
                        proper_nouns=[],
                        segments=[],
                        wav_src_path=wav_src,
                    )

            self.assertEqual(list(clips_dir.iterdir()), [])

    def test_import_cli_emits_exact_progress_events_and_clip_meta_json(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            clips_dir = Path(tmp) / "clips"

            fake_info = {
                "id": "8_DemoVid42",
                "title": "Software Factories",
                "channel": "AI Engineering",
                "duration": 5561,
                "formats": [
                    {
                        "format_id": "234-20",
                        "ext": "mp4",
                        "vcodec": "none",
                        "acodec": None,
                        "protocol": "m3u8_native",
                        "language": "en-US",
                        "format_note": "English (US) original (default), high",
                        "url": "https://manifest.googlevideo.com/fake.m3u8",
                    }
                ],
            }

            def fake_hls_download(
                chosen: dict,
                start_sec: float,
                end_sec: float,
                tmp_dir: Path,
                wav_path: Path,
            ) -> None:
                iw.emit_progress("downloading", 35)
                _write_test_wav(wav_path, duration_sec=end_sec - start_sec)

            fake_words = [
                iw.WordTok("Welcome", 0.2, 0.7),
                iw.WordTok("to", 0.75, 0.9),
                iw.WordTok("Nora", 0.95, 1.4),
                iw.WordTok("Reed's", 1.45, 1.9),
                iw.WordTok("software", 2.0, 2.5),
                iw.WordTok("factory.", 2.55, 3.2),
            ]

            out = io.StringIO()
            err = io.StringIO()
            with (
                mock.patch.object(iw, "_extract_youtube_info", return_value=fake_info),
                mock.patch.object(iw, "_download_hls_to_wav", side_effect=fake_hls_download),
                mock.patch.object(iw, "transcribe_wav_local", return_value=fake_words),
                contextlib.redirect_stdout(out),
                contextlib.redirect_stderr(err),
            ):
                rc = iw.main([
                    "import",
                    "--url", "https://www.youtube.com/watch?v=8_DemoVid42",
                    "--start", "0",
                    "--end", "15",
                    "--clip-id", "yt-8-demovid42-0000-0015",
                    "--title", "Software Factory Intro",
                    "--clips-dir", str(clips_dir),
                ])

            self.assertEqual(rc, 0, err.getvalue())
            progress_lines = [ln for ln in err.getvalue().splitlines() if ln.startswith("PROGRESS:")]
            self.assertEqual(progress_lines, [
                'PROGRESS:{"stage":"downloading","progress_pct":15}',
                'PROGRESS:{"stage":"downloading","progress_pct":35}',
                'PROGRESS:{"stage":"transcribing","progress_pct":50}',
                'PROGRESS:{"stage":"segmenting","progress_pct":82}',
                'PROGRESS:{"stage":"writing","progress_pct":95}',
            ])

            meta = json.loads(out.getvalue())
            self.assertEqual(meta, {
                "id": "yt-8-demovid42-0000-0015",
                "title": "Software Factory Intro",
                "source": "YouTube · AI Engineering (00:00–00:15)",
                "kind": "podcast",
                "duration_ms": 15000,
                "segment_count": 1,
                "blindspot_count": 0,
            })
            self.assertTrue((clips_dir / "yt-8-demovid42-0000-0015" / "segments.json").is_file())
            self.assertTrue((clips_dir / "yt-8-demovid42-0000-0015" / "audio.wav").is_file())
            self.assertTrue((clips_dir / "yt-8-demovid42-0000-0015" / "blindspots.md").is_file())

    def test_import_succeeds_when_temp_cleanup_fails_after_commit(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            clips_dir = Path(tmp) / "clips"
            fake_info = {
                "id": "8_DemoVid42",
                "title": "Software Factories",
                "channel": "AI Engineering",
                "duration": 5561,
                "formats": [
                    {
                        "format_id": "234-20",
                        "ext": "mp4",
                        "vcodec": "none",
                        "acodec": None,
                        "protocol": "m3u8_native",
                        "language": "en-US",
                        "format_note": "English (US) original (default), high",
                        "url": "https://manifest.googlevideo.com/fake.m3u8",
                    }
                ],
            }

            def fake_hls(chosen, start_sec, end_sec, tmp_dir: Path, wav_path: Path) -> None:
                iw.emit_progress("downloading", 35)
                _write_test_wav(wav_path, duration_sec=end_sec - start_sec)

            fake_words = [
                iw.WordTok("Welcome", 0.2, 0.7),
                iw.WordTok("to", 0.75, 0.9),
                iw.WordTok("Nora", 0.95, 1.4),
                iw.WordTok("Reed's", 1.45, 1.9),
                iw.WordTok("software", 2.0, 2.5),
                iw.WordTok("factory.", 2.55, 3.2),
            ]
            out = io.StringIO()
            err = io.StringIO()
            real_rmtree = shutil.rmtree
            cleanup_failures: list[str] = []

            def busy_rmtree(path, *args, **kwargs):
                cleanup_failures.append(os.fspath(path))
                if kwargs.get("ignore_errors"):
                    return None
                onexc = kwargs.get("onexc") or kwargs.get("onerror")
                if onexc is not None:
                    onexc(os.unlink, path, OSError("simulated busy temp cleanup"))
                    return None
                raise OSError("simulated busy temp cleanup")

            try:
                with (
                    mock.patch.object(iw, "_extract_youtube_info", return_value=fake_info),
                    mock.patch.object(iw, "_download_hls_to_wav", side_effect=fake_hls),
                    mock.patch.object(iw, "transcribe_wav_local", return_value=fake_words),
                    mock.patch.object(iw.shutil, "rmtree", side_effect=busy_rmtree),
                    contextlib.redirect_stdout(out),
                    contextlib.redirect_stderr(err),
                ):
                    rc = iw.main([
                        "import",
                        "--url", "https://www.youtube.com/watch?v=8_DemoVid42",
                        "--start", "0",
                        "--end", "15",
                        "--clip-id", "yt-8-demovid42-0000-0015",
                        "--title", "Software Factory Intro",
                        "--clips-dir", str(clips_dir),
                    ])
            finally:
                for path in cleanup_failures:
                    if os.path.exists(path):
                        real_rmtree(path, ignore_errors=True)

            self.assertEqual(rc, 0, err.getvalue())
            self.assertTrue(cleanup_failures)
            self.assertTrue((clips_dir / "yt-8-demovid42-0000-0015" / "segments.json").is_file())


class TestPinnedBaseEnModelPreparation(unittest.TestCase):
    def _fake_specs(self):
        contents = {
            "config.json": b"config",
            "model.bin": b"model-weights",
            "tokenizer.json": b"tokenizer-json",
            "vocabulary.txt": b"vocab-txt",
        }
        specs = tuple(
            iw.ModelFileSpec(name, len(data), hashlib.sha256(data).hexdigest())
            for name, data in contents.items()
        )
        return specs, contents

    def _response(self, data: bytes):
        class _Resp:
            def __init__(self, payload: bytes) -> None:
                self._payload = payload
                self._pos = 0

            def __enter__(self):
                return self

            def __exit__(self, *exc):
                return False

            def read(self, size: int = -1) -> bytes:
                if self._pos >= len(self._payload):
                    return b""
                if size is None or size < 0:
                    size = len(self._payload) - self._pos
                chunk = self._payload[self._pos : self._pos + max(1, min(size, 3))]
                self._pos += len(chunk)
                return chunk

        return _Resp(data)

    def _ranged_response(self, data: bytes, *, status: int = 200, content_range: str | None = None):
        resp = io.BytesIO(data)
        resp.status = status
        resp.headers = {"Content-Range": content_range} if content_range else {}
        return resp

    def test_stale_part_cleanup_only_removes_known_model_parts(self) -> None:
        specs, contents = self._fake_specs()
        with tempfile.TemporaryDirectory() as tmp:
            cache_root = Path(tmp)
            model_dir = cache_root / "base.en"
            model_dir.mkdir(parents=True)
            for spec in specs:
                (model_dir / spec.name).write_bytes(contents[spec.name])

            targeted = [
                model_dir / f"{spec.name}.part-abcd1234" for spec in specs
            ]
            untouched = [
                model_dir / "unrelated.bin.part-abcd1234",
                model_dir / "notes.txt.part-12345678",
                model_dir / "model.bin.part-",
                model_dir / "model.bin.part-bad.suffix",
                model_dir / "config.json.part-keep-dir",
            ]
            for path in targeted + untouched[:-1]:
                path.write_bytes(b"stale")
            untouched[-1].mkdir()

            with mock.patch.object(iw, "BASE_EN_FILES", specs):
                iw.ensure_base_en_model(
                    cache_root=cache_root,
                    opener=lambda *a, **k: (_ for _ in ()).throw(
                        AssertionError("complete cache must not hit network")
                    ),
                    sleep=lambda _: None,
                )

            for path in targeted:
                self.assertFalse(path.exists(), path.name)
            for path in untouched:
                self.assertTrue(path.exists(), path.name)

    def test_real_pinned_constants_match_fixed_source_and_hashes(self) -> None:
        self.assertEqual(
            iw.BASE_EN_REVISION,
            "3d3d5dee26484f91867d81cb899cfcf72b96be6c",
        )
        self.assertEqual(
            iw.BASE_EN_RESOLVE_BASE,
            "https://huggingface.co/Systran/faster-whisper-base.en/resolve/"
            "3d3d5dee26484f91867d81cb899cfcf72b96be6c",
        )
        names = {spec.name: spec for spec in iw.BASE_EN_FILES}
        self.assertEqual(
            set(names),
            {"config.json", "model.bin", "tokenizer.json", "vocabulary.txt"},
        )
        self.assertEqual(names["model.bin"].size, 145216508)
        self.assertEqual(
            names["model.bin"].sha256,
            "2a166925539a16005f14ff328359f9b9adb9dc4fb631bb3b227526862e93e2ef",
        )
        for spec in iw.BASE_EN_FILES:
            self.assertEqual(len(spec.sha256), 64)
            self.assertTrue(all(c in "0123456789abcdef" for c in spec.sha256))

    def test_downloads_pinned_urls_emits_model_progress_and_reuses_cache_offline(self) -> None:
        specs, contents = self._fake_specs()
        with tempfile.TemporaryDirectory() as tmp:
            cache_root = Path(tmp) / "model-cache"
            requested: list[str] = []

            def fake_open(req, timeout=30.0):
                self.assertEqual(timeout, 30.0)
                url = req.full_url
                requested.append(url)
                name = url.rsplit("/", 1)[-1]
                return self._response(contents[name])

            progress: list[int] = []
            with mock.patch.object(iw, "BASE_EN_FILES", specs):
                model_dir = iw.ensure_base_en_model(
                    cache_root=cache_root,
                    progress=progress.append,
                    retries=0,
                    retry_delay=0.0,
                    opener=fake_open,
                    sleep=lambda _: None,
                )

            self.assertEqual(Path(model_dir), cache_root / "base.en")
            expected_urls = {
                f"{iw.BASE_EN_RESOLVE_BASE}/{spec.name}" for spec in specs
            }
            self.assertEqual(set(requested), expected_urls)
            self.assertEqual(len(requested), len(specs))
            for spec in specs:
                self.assertEqual(
                    (cache_root / "base.en" / spec.name).read_bytes(),
                    contents[spec.name],
                )

            with mock.patch.object(iw, "BASE_EN_FILES", specs):
                self.assertTrue(iw.is_model_cache_complete(cache_root / "base.en"))

            self.assertEqual(progress[0], 36)
            self.assertEqual(progress[-1], 49)
            self.assertTrue(all(36 <= pct <= 49 for pct in progress))
            self.assertEqual(progress, sorted(progress))

            # Second call must reuse the complete cache with zero network access.
            def fail_open(*_args, **_kwargs):
                raise AssertionError("offline cache reuse must not touch the network")

            reuse_progress: list[int] = []
            with mock.patch.object(iw, "BASE_EN_FILES", specs):
                reused = iw.ensure_base_en_model(
                    cache_root=cache_root,
                    progress=reuse_progress.append,
                    opener=fail_open,
                    sleep=lambda _: None,
                )
            self.assertEqual(Path(reused), cache_root / "base.en")
            self.assertEqual(reuse_progress, [])

    def test_env_cache_dir_with_direct_base_en_files_is_reused_offline(self) -> None:
        specs, contents = self._fake_specs()
        with tempfile.TemporaryDirectory() as tmp:
            cache_root = Path(tmp)
            for spec in specs:
                (cache_root / spec.name).write_bytes(contents[spec.name])

            progress: list[int] = []

            def fail_open(*_args, **_kwargs):
                raise AssertionError("complete cache must reuse offline")

            with (
                mock.patch.object(iw, "BASE_EN_FILES", specs),
                mock.patch.dict(os.environ, {iw.MORA_MODEL_CACHE_ENV: str(cache_root)}),
            ):
                model_dir = iw.ensure_base_en_model(
                    progress=progress.append,
                    opener=fail_open,
                    sleep=lambda _: None,
                )
            self.assertEqual(Path(model_dir), cache_root)
            self.assertEqual(progress, [])

    def test_temporarily_locked_model_renames_without_redownload(self) -> None:
        specs, contents = self._fake_specs()
        spec = specs[0]
        opener = mock.Mock(return_value=self._response(contents[spec.name]))
        replace = os.replace
        attempts = []

        def locked_once(src, dst):
            attempts.append(src)
            if len(attempts) == 1:
                raise PermissionError("scanning")
            replace(src, dst)

        with tempfile.TemporaryDirectory() as tmp, mock.patch("os.replace", side_effect=locked_once):
            dest = Path(tmp) / spec.name
            iw._download_model_file(
                "https://example.test/config.json", dest, spec, timeout=30,
                retries=1, retry_delay=0, opener=opener, sleep=lambda _: None,
                on_progress=lambda _: None,
            )
            self.assertEqual(dest.read_bytes(), contents[spec.name])
            self.assertEqual(len(attempts), 2)
            self.assertEqual(attempts[0], attempts[1])
            opener.assert_called_once()

    def test_corrupt_cached_file_is_redownloaded_only(self) -> None:
        specs, contents = self._fake_specs()
        with tempfile.TemporaryDirectory() as tmp:
            cache_root = Path(tmp)
            with mock.patch.object(iw, "BASE_EN_FILES", specs):
                initial_requests: list[str] = []
                iw.ensure_base_en_model(
                    cache_root=cache_root,
                    opener=lambda req, timeout=30.0: (
                        initial_requests.append(req.full_url) or self._response(contents[req.full_url.rsplit('/', 1)[-1]])
                    ),
                    retries=0,
                    retry_delay=0.0,
                    sleep=lambda _: None,
                )
                model_path = cache_root / "base.en" / "model.bin"
                model_path.write_bytes(b"x" * specs[1].size)

                redo_requests: list[str] = []
                iw.ensure_base_en_model(
                    cache_root=cache_root,
                    opener=lambda req, timeout=30.0: (
                        redo_requests.append(req.full_url) or self._response(contents[req.full_url.rsplit('/', 1)[-1]])
                    ),
                    retries=0,
                    retry_delay=0.0,
                    sleep=lambda _: None,
                )
            self.assertEqual(
                redo_requests,
                [f"{iw.BASE_EN_RESOLVE_BASE}/model.bin"],
            )
            self.assertEqual(model_path.read_bytes(), contents["model.bin"])
            self.assertEqual(list((cache_root / "base.en").glob("*.part-*")), [])

    def test_retries_after_timeout_and_cleans_partial_files(self) -> None:
        specs, contents = self._fake_specs()
        with tempfile.TemporaryDirectory() as tmp:
            calls: list[str] = []
            sleeps: list[float] = []

            def flaky_open(req, timeout=30.0):
                calls.append(req.full_url)
                if len(calls) == 1:
                    raise TimeoutError("simulated read timeout")
                name = req.full_url.rsplit("/", 1)[-1]
                return self._response(contents[name])

            with mock.patch.object(iw, "BASE_EN_FILES", specs):
                model_dir = iw.ensure_base_en_model(
                    cache_root=Path(tmp),
                    opener=flaky_open,
                    retries=2,
                    retry_delay=0.25,
                    sleep=sleeps.append,
                )
            self.assertEqual(Path(model_dir), Path(tmp) / "base.en")
            self.assertEqual(len(calls), len(specs) + 1)
            self.assertEqual(sleeps, [0.25])
            self.assertEqual(list((Path(tmp) / "base.en").glob("*.part-*")), [])
            for spec in specs:
                self.assertEqual(
                    (Path(tmp) / "base.en" / spec.name).read_bytes(),
                    contents[spec.name],
                )

    def test_exhausted_retries_and_hash_mismatch_raise_media_error(self) -> None:
        specs, contents = self._fake_specs()
        with tempfile.TemporaryDirectory() as tmp:
            calls: list[str] = []

            def always_timeout(req, timeout=30.0):
                calls.append(req.full_url)
                raise TimeoutError("network timeout")

            with mock.patch.object(iw, "BASE_EN_FILES", specs):
                with self.assertRaises(iw.MediaError):
                    iw.ensure_base_en_model(
                        cache_root=Path(tmp),
                        opener=always_timeout,
                        retries=1,
                        retry_delay=0.0,
                        sleep=lambda _: None,
                    )
            self.assertEqual(len(calls), 2)
            self.assertEqual(list((Path(tmp)).glob("**/*.part-*")), [])

        one_spec = (iw.ModelFileSpec("config.json", len(b"good"), hashlib.sha256(b"good").hexdigest()),)
        with tempfile.TemporaryDirectory() as tmp:
            with mock.patch.object(iw, "BASE_EN_FILES", one_spec):
                with self.assertRaises(iw.MediaError) as ctx:
                    iw.ensure_base_en_model(
                        cache_root=Path(tmp),
                        opener=lambda req, timeout=30.0: self._response(b"evil"),
                        retries=0,
                        retry_delay=0.0,
                        sleep=lambda _: None,
                    )
            self.assertIn("sha256 mismatch", str(ctx.exception))
            self.assertFalse((Path(tmp) / "base.en" / "config.json").exists())

    def test_short_read_resumes_from_part_with_range(self) -> None:
        payload = b"0123456789abcdef"
        spec = iw.ModelFileSpec(
            "config.json", len(payload), hashlib.sha256(payload).hexdigest()
        )
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "config.json"
            ranges: list[str | None] = []
            progress: list[int] = []

            def fake_open(req, timeout=30.0):
                ranges.append(req.get_header("Range"))
                if len(ranges) == 1:
                    return self._ranged_response(payload[:6], status=200)
                return self._ranged_response(
                    payload[6:],
                    status=206,
                    content_range=f"bytes 6-{len(payload) - 1}/{len(payload)}",
                )

            iw._download_model_file(
                "https://example.test/config.json",
                dest,
                spec,
                timeout=30.0,
                retries=1,
                retry_delay=0.0,
                opener=fake_open,
                sleep=lambda _: None,
                on_progress=progress.append,
            )
            self.assertEqual(ranges, [None, "bytes=6-"])
            self.assertEqual(dest.read_bytes(), payload)
            self.assertEqual(list(Path(tmp).glob("*.part-*")), [])
            self.assertEqual(progress, sorted(progress))

    def test_ignored_range_200_overwrites_part_from_scratch(self) -> None:
        payload = b"0123456789abcdef"
        spec = iw.ModelFileSpec(
            "config.json", len(payload), hashlib.sha256(payload).hexdigest()
        )
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "config.json"
            ranges: list[str | None] = []
            progress: list[int] = []

            def fake_open(req, timeout=30.0):
                ranges.append(req.get_header("Range"))
                if len(ranges) == 1:
                    return self._ranged_response(payload[:5], status=200)
                return self._ranged_response(payload, status=200)

            iw._download_model_file(
                "https://example.test/config.json",
                dest,
                spec,
                timeout=30.0,
                retries=1,
                retry_delay=0.0,
                opener=fake_open,
                sleep=lambda _: None,
                on_progress=progress.append,
            )
            self.assertEqual(ranges, [None, "bytes=5-"])
            self.assertEqual(dest.read_bytes(), payload)
            self.assertEqual(list(Path(tmp).glob("*.part-*")), [])
            self.assertEqual(progress, sorted(progress))

    def test_bad_content_range_is_rejected_without_touching_existing_file(self) -> None:
        payload = b"0123456789abcdef"
        spec = iw.ModelFileSpec(
            "config.json", len(payload), hashlib.sha256(payload).hexdigest()
        )
        for bad_range in (
            "bytes 0-15/16",
            "bytes 5-15/17",
            "bytes 5-15/*",
            "bytes */16",
        ):
            with self.subTest(bad_range=bad_range), tempfile.TemporaryDirectory() as tmp:
                dest = Path(tmp) / "config.json"
                dest.write_bytes(b"keep-me")
                calls = 0

                def fake_open(req, timeout=30.0):
                    nonlocal calls
                    calls += 1
                    if calls == 1:
                        return self._ranged_response(payload[:5], status=200)
                    return self._ranged_response(
                        payload[5:], status=206, content_range=bad_range
                    )

                with self.assertRaises(iw.MediaError):
                    iw._download_model_file(
                        "https://example.test/config.json",
                        dest,
                        spec,
                        timeout=30.0,
                        retries=1,
                        retry_delay=0.0,
                        opener=fake_open,
                        sleep=lambda _: None,
                        on_progress=lambda _: None,
                    )
                self.assertEqual(calls, 2)
                self.assertEqual(dest.read_bytes(), b"keep-me")
                self.assertEqual(list(Path(tmp).glob("*.part-*")), [])

    def test_short_read_resume_exhaustion_cleans_part(self) -> None:
        payload = b"0123456789abcdef"
        spec = iw.ModelFileSpec(
            "config.json", len(payload), hashlib.sha256(payload).hexdigest()
        )
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "config.json"
            ranges: list[str | None] = []

            def fake_open(req, timeout=30.0):
                ranges.append(req.get_header("Range"))
                if len(ranges) == 1:
                    return self._ranged_response(payload[:4], status=200)
                return self._ranged_response(
                    payload[4:8], status=206, content_range="bytes 4-7/16"
                )

            with self.assertRaises(iw.MediaError):
                iw._download_model_file(
                    "https://example.test/config.json",
                    dest,
                    spec,
                    timeout=30.0,
                    retries=1,
                    retry_delay=0.0,
                    opener=fake_open,
                    sleep=lambda _: None,
                    on_progress=lambda _: None,
                )
            self.assertEqual(ranges, [None, "bytes=4-"])
            self.assertFalse(dest.exists())
            self.assertEqual(list(Path(tmp).glob("*.part-*")), [])


class TestPackagedModelFlowAndSelfTest(unittest.TestCase):
    def _fake_info(self) -> dict:
        return {
            "id": "8_DemoVid42",
            "title": "Software Factories",
            "channel": "AI Engineering",
            "duration": 5561,
            "formats": [
                {
                    "format_id": "234-20",
                    "ext": "mp4",
                    "vcodec": "none",
                    "acodec": None,
                    "protocol": "m3u8_native",
                    "language": "en-US",
                    "format_note": "English (US) original (default), high",
                    "url": "https://manifest.googlevideo.com/fake.m3u8",
                }
            ],
        }

    def _fake_words(self):
        return [
            iw.WordTok("Welcome", 0.2, 0.7),
            iw.WordTok("to", 0.75, 0.9),
            iw.WordTok("Nora", 0.95, 1.4),
            iw.WordTok("Reed's", 1.45, 1.9),
            iw.WordTok("software", 2.0, 2.5),
            iw.WordTok("factory.", 2.55, 3.2),
        ]

    def test_packaged_import_prepares_model_before_transcribing(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            clips_dir = Path(tmp) / "clips"
            model_dir = Path(tmp) / "model-cache" / "base.en"
            seen_model_paths: list[str] = []

            def fake_hls(chosen, start_sec, end_sec, tmp_dir: Path, wav_path: Path) -> None:
                iw.emit_progress("downloading", 35)
                _write_test_wav(wav_path, duration_sec=end_sec - start_sec)

            def fake_ensure(**kwargs):
                cb = kwargs.get("progress")
                for pct in (36, 43, 49):
                    if cb is not None:
                        cb(pct)
                return str(model_dir)

            def fake_transcribe(audio, model_path: str):
                seen_model_paths.append(model_path)
                return self._fake_words()

            out = io.StringIO()
            err = io.StringIO()
            with (
                mock.patch.object(iw, "is_packaged_app", return_value=True),
                mock.patch.object(iw, "ensure_base_en_model", side_effect=fake_ensure),
                mock.patch.object(iw, "_extract_youtube_info", return_value=self._fake_info()),
                mock.patch.object(iw, "_download_hls_to_wav", side_effect=fake_hls),
                mock.patch.object(iw, "transcribe_wav_local", side_effect=fake_transcribe),
                contextlib.redirect_stdout(out),
                contextlib.redirect_stderr(err),
            ):
                rc = iw.main([
                    "import",
                    "--url", "https://www.youtube.com/watch?v=8_DemoVid42",
                    "--start", "0",
                    "--end", "15",
                    "--clip-id", "yt-8-demovid42-0000-0015",
                    "--title", "Software Factory Intro",
                    "--clips-dir", str(clips_dir),
                ])

            self.assertEqual(rc, 0, err.getvalue())
            progress_lines = [ln for ln in err.getvalue().splitlines() if ln.startswith("PROGRESS:")]
            self.assertEqual(progress_lines, [
                'PROGRESS:{"stage":"downloading","progress_pct":15}',
                'PROGRESS:{"stage":"downloading","progress_pct":35}',
                'PROGRESS:{"stage":"model","progress_pct":36}',
                'PROGRESS:{"stage":"model","progress_pct":43}',
                'PROGRESS:{"stage":"model","progress_pct":49}',
                'PROGRESS:{"stage":"transcribing","progress_pct":50}',
                'PROGRESS:{"stage":"segmenting","progress_pct":82}',
                'PROGRESS:{"stage":"writing","progress_pct":95}',
            ])
            self.assertEqual(seen_model_paths, [str(model_dir)])
            self.assertEqual(json.loads(out.getvalue())["segment_count"], 1)

    def test_packaged_import_with_explicit_model_skips_base_en_preparation(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            clips_dir = Path(tmp) / "clips"
            seen_model_paths: list[str] = []

            def fake_hls(chosen, start_sec, end_sec, tmp_dir: Path, wav_path: Path) -> None:
                iw.emit_progress("downloading", 35)
                _write_test_wav(wav_path, duration_sec=end_sec - start_sec)

            def fake_transcribe(audio, model_path: str):
                seen_model_paths.append(model_path)
                return self._fake_words()

            out = io.StringIO()
            err = io.StringIO()
            with (
                mock.patch.object(iw, "is_packaged_app", return_value=True),
                mock.patch.object(iw, "ensure_base_en_model", side_effect=AssertionError("must not prepare base.en")),
                mock.patch.object(iw, "_extract_youtube_info", return_value=self._fake_info()),
                mock.patch.object(iw, "_download_hls_to_wav", side_effect=fake_hls),
                mock.patch.object(iw, "transcribe_wav_local", side_effect=fake_transcribe),
                contextlib.redirect_stdout(out),
                contextlib.redirect_stderr(err),
            ):
                rc = iw.main([
                    "import",
                    "--url", "https://www.youtube.com/watch?v=8_DemoVid42",
                    "--start", "0",
                    "--end", "15",
                    "--clip-id", "yt-8-demovid42-0000-0015",
                    "--title", "Software Factory Intro",
                    "--clips-dir", str(clips_dir),
                    "--whisper-model", "/custom/model",
                ])
            self.assertEqual(rc, 0, err.getvalue())
            self.assertEqual(seen_model_paths, ["/custom/model"])
            self.assertNotIn('"stage":"model"', err.getvalue())

    def test_self_test_outputs_json_text_and_measurements(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            wav = Path(tmp) / "controlled.wav"
            _write_test_wav(wav, duration_sec=1.5)
            seen_model_paths: list[str] = []

            def fake_transcribe(audio, model_path: str):
                seen_model_paths.append(model_path)
                return self._fake_words()

            out = io.StringIO()
            err = io.StringIO()
            with (
                mock.patch.object(iw, "transcribe_wav_local", side_effect=fake_transcribe),
                contextlib.redirect_stdout(out),
                contextlib.redirect_stderr(err),
            ):
                rc = iw.main(["self-test", "--wav", str(wav)])

            self.assertEqual(rc, 0, err.getvalue())
            self.assertEqual(len(out.getvalue().strip().splitlines()), 1)
            result = json.loads(out.getvalue())
            self.assertEqual(result["status"], "ok")
            self.assertEqual(result["text"], "Welcome to Nora Reed's software factory.")
            self.assertEqual(result["word_count"], 6)
            self.assertEqual(result["wav_duration_ms"], 1500)
            self.assertEqual(result["sample_rate"], 16000)
            self.assertEqual(result["model"], "base.en")
            self.assertEqual(seen_model_paths, ["base.en"])
            for key in (
                "wav_load_ms",
                "model_prepare_ms",
                "transcribe_ms",
                "total_ms",
                "real_time_factor",
            ):
                self.assertIn(key, result)
                self.assertIn(key, result["measurements"])
                self.assertIsInstance(result[key], (int, float))
            self.assertEqual(result["measurements"]["word_count"], 6)
            self.assertEqual(result["first_word_start_sec"], 0.2)
            self.assertEqual(result["last_word_end_sec"], 3.2)
            self.assertEqual(len(result["words"]), 6)

    def test_self_test_packaged_prepares_model_with_progress(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            wav = Path(tmp) / "controlled.wav"
            _write_test_wav(wav, duration_sec=1.0)
            model_dir = Path(tmp) / "models" / "base.en"
            seen: list[str] = []

            def fake_ensure(**kwargs):
                cb = kwargs.get("progress")
                if cb is not None:
                    cb(36)
                    cb(49)
                return str(model_dir)

            def fake_transcribe(audio, model_path: str):
                seen.append(model_path)
                return self._fake_words()

            out = io.StringIO()
            err = io.StringIO()
            with (
                mock.patch.object(iw, "is_packaged_app", return_value=True),
                mock.patch.object(iw, "ensure_base_en_model", side_effect=fake_ensure),
                mock.patch.object(iw, "transcribe_wav_local", side_effect=fake_transcribe),
                contextlib.redirect_stdout(out),
                contextlib.redirect_stderr(err),
            ):
                rc = iw.main(["self-test", "--wav", str(wav)])

            self.assertEqual(rc, 0, err.getvalue())
            self.assertEqual(seen, [str(model_dir)])
            progress_lines = [ln for ln in err.getvalue().splitlines() if ln.startswith("PROGRESS:")]
            self.assertEqual(progress_lines, [
                'PROGRESS:{"stage":"model","progress_pct":36}',
                'PROGRESS:{"stage":"model","progress_pct":49}',
            ])
            self.assertEqual(json.loads(out.getvalue())["text"], "Welcome to Nora Reed's software factory.")

    def test_self_test_rejects_missing_or_invalid_wav_with_clean_stdout(self) -> None:
        out = io.StringIO()
        err = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            rc = iw.main(["self-test", "--wav", "/tmp/definitely-missing-mora.wav"])
        self.assertEqual(rc, 1)
        self.assertEqual(out.getvalue(), "")
        self.assertIn("ERROR:", err.getvalue())

        with tempfile.TemporaryDirectory() as tmp:
            bad = Path(tmp) / "bad.wav"
            bad.write_bytes(b"not a wav")
            out = io.StringIO()
            err = io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                rc = iw.main(["self-test", "--wav", str(bad)])
            self.assertEqual(rc, 1)
            self.assertEqual(out.getvalue(), "")
            self.assertIn("ERROR:", err.getvalue())


class TestMediaErrorSanitization(unittest.TestCase):
    SENSITIVE_URL = (
        "https://203.0.113.9/api/v1/stream/seg.ts"
        "?expire=9999&sig=TOPSECRET&ip=198.51.100.7"
    )

    def test_worker_preserves_only_known_error_categories(self):
        for message, category in (
            ("Remote end closed connection without response", "network error"),
            ("Video unavailable", "video unavailable"),
            ("Private video", "video unavailable"),
            ("Sign in to confirm", "forbidden"),
            ("[Errno 28] No space left on device", "disk full"),
            ("[WinError 112] disk", "disk full"),
            ("Permission denied", "permission denied"),
            ("Unknown download failure", "download error"),
        ):
            text = f"{message} {self.SENSITIVE_URL}"
            self.assertEqual(iw._media_error_detail(text), category)
            self.assertEqual(iw._media_error_detail(RuntimeError(text)), category)

    def test_multiline_conversion_failure_keeps_stage_on_last_line(self):
        result = types.SimpleNamespace(returncode=1, stderr="first\r\nsecond\n")
        with mock.patch.object(iw.subprocess, "run", return_value=result):
            with self.assertRaises(iw.MediaError) as error:
                iw._run_ffmpeg_to_wav("ffmpeg", Path("a"), Path("b"), 0, None)
        self.assertEqual(str(error.exception), "ffmpeg conversion failed (exit 1): first second")

    def test_hls_http_error_hides_signed_url_and_ip_keeps_status(self) -> None:
        err = urllib.error.HTTPError(
            self.SENSITIVE_URL, 403, "Forbidden", {}, None
        )
        with (
            mock.patch.object(iw.urllib.request, "urlopen", side_effect=err),
            mock.patch.object(iw.time, "sleep", return_value=None),
        ):
            with self.assertRaises(iw.MediaError) as ctx:
                iw._http_get_bytes(self.SENSITIVE_URL, retries=0)
        msg = str(ctx.exception)
        self.assertIn("HTTP 403", msg)
        for leaked in ("TOPSECRET", "203.0.113.9", "198.51.100.7", "http", "expire", "sig="):
            self.assertNotIn(leaked, msg)

    def test_hls_network_timeout_hides_url_keeps_type(self) -> None:
        with (
            mock.patch.object(
                iw.urllib.request,
                "urlopen",
                side_effect=urllib.error.URLError(TimeoutError("timed out")),
            ),
            mock.patch.object(iw.time, "sleep", return_value=None),
        ):
            with self.assertRaises(iw.MediaError) as ctx:
                iw._http_get_bytes(self.SENSITIVE_URL, retries=0)
        msg = str(ctx.exception)
        self.assertIn("timeout", msg)
        for leaked in ("TOPSECRET", "203.0.113.9", "198.51.100.7", "http", "sig="):
            self.assertNotIn(leaked, msg)

    def test_hls_invalid_url_hides_url_and_does_not_retry(self) -> None:
        errors = [
            iw.http.client.InvalidURL(f"bad URL: {self.SENSITIVE_URL}"),
            ValueError(f"invalid URL: {self.SENSITIVE_URL}"),
        ]
        for error in errors:
            with self.subTest(error=type(error).__name__):
                with (
                    mock.patch.object(iw.urllib.request, "urlopen", side_effect=error) as urlopen_mock,
                    mock.patch.object(iw.time, "sleep") as sleep_mock,
                ):
                    with self.assertRaises(iw.MediaError) as ctx:
                        iw._http_get_bytes(self.SENSITIVE_URL, retries=3)
                msg = str(ctx.exception)
                self.assertEqual(urlopen_mock.call_count, 1)
                sleep_mock.assert_not_called()
                for leaked in ("TOPSECRET", "203.0.113.9", "198.51.100.7", "http", "expire", "sig="):
                    self.assertNotIn(leaked, msg)

    def test_hls_generic_http_exception_is_wrapped_and_sanitized(self) -> None:
        error = iw.http.client.BadStatusLine(f"bad status from {self.SENSITIVE_URL}")
        with (
            mock.patch.object(iw.urllib.request, "urlopen", side_effect=error),
            mock.patch.object(iw.time, "sleep", return_value=None),
        ):
            with self.assertRaises(iw.MediaError) as ctx:
                iw._http_get_bytes(self.SENSITIVE_URL, retries=1)
        msg = str(ctx.exception)
        self.assertIn("network error", msg)
        for leaked in ("TOPSECRET", "203.0.113.9", "198.51.100.7", "http", "expire", "sig="):
            self.assertNotIn(leaked, msg)

    def test_direct_download_error_hides_signed_url_keeps_http_status(self) -> None:
        class FakeYDL:
            def __init__(self, opts):
                self.opts = opts

            def __enter__(self):
                return self

            def __exit__(self, *exc):
                return False

            def download(self, urls):
                raise RuntimeError(
                    f"ERROR: unable to download {self_url} (HTTP Error 403: Forbidden)"
                )

        self_url = self.SENSITIVE_URL
        fake_module = types.SimpleNamespace(YoutubeDL=FakeYDL)
        with tempfile.TemporaryDirectory() as tmp:
            with mock.patch.dict(sys.modules, {"yt_dlp": fake_module}):
                with self.assertRaises(iw.MediaError) as ctx:
                    iw._download_direct_to_wav(
                        self_url,
                        {"format_id": "234-20"},
                        0.0,
                        15.0,
                        Path(tmp),
                        Path(tmp) / "audio.wav",
                    )
        msg = str(ctx.exception)
        self.assertIn("HTTP 403", msg)
        for leaked in ("TOPSECRET", "203.0.113.9", "198.51.100.7", "http", "expire", "sig="):
            self.assertNotIn(leaked, msg)

    def test_metadata_extraction_error_hides_signed_url_keeps_http_status(self) -> None:
        class FakeYDL:
            def __init__(self, opts):
                self.opts = opts

            def __enter__(self):
                return self

            def __exit__(self, *exc):
                return False

            def extract_info(self, url, download=False):
                self.url = url
                raise RuntimeError(
                    f"ERROR: failed {self.url} HTTP Error 429: Too Many Requests"
                )

        fake_module = types.SimpleNamespace(YoutubeDL=FakeYDL)
        with mock.patch.dict(sys.modules, {"yt_dlp": fake_module}):
            with self.assertRaises(iw.MediaError) as ctx:
                iw._extract_youtube_info(self.SENSITIVE_URL)
        msg = str(ctx.exception)
        self.assertIn("HTTP 429", msg)
        for leaked in ("TOPSECRET", "203.0.113.9", "198.51.100.7", "http", "expire", "sig="):
            self.assertNotIn(leaked, msg)

    def test_ytdl_logger_error_sanitizes_signed_url(self) -> None:
        err = io.StringIO()
        logger = iw._QuietYdlLogger()
        with contextlib.redirect_stderr(err):
            logger.error(f"ERROR: failed {self.SENSITIVE_URL} HTTP Error 403: Forbidden")
        text = err.getvalue()
        self.assertIn("HTTP 403", text)
        for leaked in ("TOPSECRET", "203.0.113.9", "198.51.100.7", "http", "expire", "sig="):
            self.assertNotIn(leaked, text)


class TestBundledTools(unittest.TestCase):
    def test_build_ytdl_options_use_bundled_deno_and_disable_remote_components(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            bundle = Path(tmp)
            deno = bundle / "deno.exe"
            deno.write_bytes(b"fake deno")
            ffmpeg = bundle / "ffmpeg.exe"
            ffmpeg.write_bytes(b"fake ffmpeg")
            with (
                mock.patch.object(iw.sys, "frozen", True, create=True),
                mock.patch.object(iw.sys, "_MEIPASS", str(bundle), create=True),
            ):
                opts = iw.build_ytdl_base_options()
                self.assertTrue(opts["quiet"])
                self.assertTrue(opts["no_warnings"])
                self.assertTrue(opts["noplaylist"])
                self.assertEqual(opts["remote_components"], [])
                self.assertEqual(
                    opts["js_runtimes"],
                    {"deno": {"path": str(deno)}},
                )
                self.assertEqual(iw.resolve_ffmpeg_exe(), str(ffmpeg))

    def test_bundle_dirs_are_empty_when_not_frozen(self) -> None:
        self.assertEqual(iw.is_packaged_app(), False)
        self.assertEqual(iw.bundle_dirs(), [])
        opts = iw.build_ytdl_base_options()
        self.assertEqual(opts["remote_components"], [])
        self.assertTrue(opts["noplaylist"])
        self.assertNotIn("js_runtimes", opts)


if __name__ == "__main__":
    unittest.main()
