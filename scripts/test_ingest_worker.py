#!/usr/bin/env python3
"""
Offline unit test suite for scripts/ingest_worker.py.

Run:
  uv run --with numpy python3 -m unittest scripts/test_ingest_worker.py
"""

from __future__ import annotations

import contextlib
import io
import json
from pathlib import Path
import struct
import sys
import tempfile
from unittest import mock
import unittest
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
            "https://www.youtube.com/watch?v=8_DemoVid42&t=120s&list=PL123",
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

    def test_build_probe_result_uses_chapter0_when_in_range(self) -> None:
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
        self.assertEqual(probe["default_end_sec"], 174)
        self.assertEqual(probe["suggested_clip_id"], "yt-8-demovid42-0000-0254")
        self.assertEqual([c["start_sec"] for c in probe["chapters"]], [0, 174, 5500])
        self.assertEqual(probe["chapters"][-1]["end_sec"], 5561)

    def test_build_probe_result_falls_back_to_180s_and_rejects_too_short(self) -> None:
        info = {
            "id": "abc12345",
            "title": "Short Intro Chapter",
            "uploader": "Fallback Channel",
            "duration": 420,
            "chapters": [{"title": "Cold Open", "start_time": 0, "end_time": 15}],
        }
        probe = iw.build_probe_result(info)
        self.assertEqual(probe["channel"], "Fallback Channel")
        self.assertEqual((probe["default_start_sec"], probe["default_end_sec"]), (0, 180))

        with self.assertRaises(iw.ValidationError):
            iw.build_probe_result({"id": "short123", "title": "Tiny", "duration": 7})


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


if __name__ == "__main__":
    unittest.main()
