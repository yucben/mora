#!/usr/bin/env python3
"""
Isolated, killable YouTube ingest & local Whisper ASR worker (ADR-0002).

Subcommands:
  probe  --url <youtube_url>
  import --url <youtube_url> --video-id <id> [--keep-video] --clip-id <slug>
         --title <title> --clips-dir <dir> [--kind podcast] [--whisper-model <dir>]
  self-test --wav <file> [--whisper-model <dir>]

Stdout emits strictly one JSON payload (`ProbeResult`, `ClipMeta`, or self-test result).
Stderr emits flushed `PROGRESS:{...}` lines and error diagnostics.
"""

from __future__ import annotations

import argparse
import base64
from contextlib import contextmanager
from contextvars import ContextVar
from functools import lru_cache
import errno
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import asdict, dataclass
import hashlib
import http.client
import json
import math
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
from typing import Any, Callable, Sequence
import urllib.error
import urllib.parse
import urllib.request
import wave

ALLOWED_YOUTUBE_HOSTS = frozenset({
    "youtube.com",
    "www.youtube.com",
    "m.youtube.com",
    "music.youtube.com",
    "youtu.be",
})

CLIP_ID_RE = re.compile(r"^[a-z0-9](?:[a-z0-9-]{0,94}[a-z0-9])?$", re.ASCII)
YOUTUBE_ID_RE = re.compile(r"^[A-Za-z0-9_-]{3,64}$", re.ASCII)
MAP_URI_RE = re.compile(r'URI=(?:"([^"]+)"|([^,\s]+))')
EXTINF_RE = re.compile(r"^#EXTINF:\s*([0-9]+(?:\.[0-9]+)?)")
SPLIT_ABBREV_INLINE_RE = re.compile(r"\b([A-Za-z])\s+\.([A-Za-z]\.)")

MIN_CLIP_SEC = 10.0
ASR_BATCH_SEC = 180

ABBREVS = frozenset({
    "u.s.", "u.s.a.", "d.c.", "mr.", "mrs.", "ms.", "dr.", "st.", "jr.", "sr.",
    "npr.", "a.m.", "p.m.", "e.g.", "i.e.", "vs.",
})

DANGLING_END_WORDS = frozenset({
    "a", "an", "the", "of", "to", "in", "on", "for", "with", "at", "by", "from", "into", "about",
    "her", "his", "their", "our", "my", "your", "its", "this", "that", "these", "those",
    "all", "some", "any", "every", "each", "no", "new", "very", "more", "most", "such",
    "is", "are", "was", "were", "be", "been", "being", "am",
    "have", "has", "had", "do", "does", "did",
    "will", "would", "can", "could", "shall", "should", "may", "might", "must",
    "and", "but", "or", "nor", "so", "yet", "because", "if", "when", "while", "where", "who", "which",
    "as", "than", "not", "just", "really", "kind", "sort",
})

CLAUSE_STARTERS = frozenset({
    "and", "but", "because", "which", "when", "while", "where", "who", "so", "although", "though",
    "if", "unless", "until", "after", "before", "since", "that", "plus", "however",
})

FORBIDDEN_BIGRAM_SPLITS = frozenset({
    ("you", "know"), ("i", "mean"), ("kind", "of"), ("sort", "of"), ("a", "lot"),
    ("coffee", "mug"), ("trump", "tower"), ("white", "house"), ("supreme", "court"),
    ("central", "bank"), ("interest", "rates"), ("mental", "health"), ("mortgage", "application"),
    ("trade", "deal"), ("high", "pressure"), ("local", "partner"), ("npr", "news"),
    ("new", "york"), ("united", "states"), ("federal", "reserve"), ("piece", "of"),
    ("software", "factory"), ("software", "factories"), ("software", "engineering"),
    ("coding", "agent"), ("coding", "agents"), ("cloud", "agent"), ("cloud", "agents"),
    ("developer", "experience"), ("unit", "test"), ("unit", "tests"),
    ("pull", "request"), ("context", "window"), ("open", "source"),
    ("large", "language"), ("machine", "learning"), ("behavioral", "economics"),
})

DAYS_AND_MONTHS = frozenset({
    "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday",
    "january", "february", "march", "april", "may", "june",
    "july", "august", "september", "october", "november", "december",
})

PROPER_NOUN_STOPWORDS = frozenset({
    "i", "i'm", "i've", "i'll", "i'd",
    "a", "an", "the", "and", "or", "but", "nor", "for", "yet", "so",
    "in", "on", "at", "to", "from", "by", "with", "about", "into", "of", "as", "over", "under",
    "is", "are", "was", "were", "be", "been", "being", "am",
    "have", "has", "had", "do", "does", "did", "will", "would", "can", "could",
    "shall", "should", "may", "might", "must",
    "this", "that", "these", "those", "there", "here", "where", "when", "why", "how",
    "what", "who", "whom", "which", "whose",
    "not", "no", "yes", "yeah", "yep", "nah", "oh", "well", "ok", "okay",
    "like", "just", "very", "really", "actually", "basically", "right", "now", "then",
    "also", "still", "even", "only", "more", "most", "some", "any", "all", "every", "each",
    "both", "other", "another", "new", "old", "good", "great", "best", "first", "last", "next",
    "we", "you", "he", "she", "it", "they", "my", "our", "your", "his", "her", "its", "their",
    "me", "us", "him", "them",
    "we're", "you're", "they're", "he's", "she's", "it's", "that's", "there's", "here's",
    "what's", "let's", "don't", "doesn't", "didn't", "won't", "can't", "isn't", "aren't",
    "wasn't", "weren't", "haven't", "hasn't", "hadn't", "wouldn't", "couldn't", "shouldn't",
    "today", "tomorrow", "yesterday", "however", "therefore", "meanwhile", "otherwise",
}) | DAYS_AND_MONTHS

TITLE_EXTRA_STOPWORDS = frozenset({
    "youtube", "podcast", "episode", "interview", "official", "video", "channel",
    "part", "full", "live", "show", "talk", "talks", "ep", "ft", "feat", "vs",
    "building", "built", "build", "making", "make", "using", "used", "use",
    "inside", "future", "modern", "world", "people", "things", "time", "way",
    "year", "years", "work", "working", "team", "teams", "code", "coding",
    "software", "engineering", "engineer", "engineers", "agent", "agents",
    "factory", "factories", "developer", "developers", "product", "design",
    "system", "systems", "company", "companies", "story", "life", "day",
    "real", "deep", "dive", "guide", "intro", "introduction", "learn", "learning",
    "behind", "scenes", "explained", "review", "update", "demo", "session",
    "scale", "scaling", "production", "cloud", "model", "models", "data",
    "test", "testing", "tests", "ship", "shipping", "fast", "faster", "better",
})

KNOWN_TECH_TERMS = {
    "poteto": "poteto",
    "github": "GitHub",
    "gitlab": "GitLab",
    "typescript": "TypeScript",
    "javascript": "JavaScript",
    "rust": "Rust",
    "python": "Python",
    "whisper": "Whisper",
    "openai": "OpenAI",
    "anthropic": "Anthropic",
    "claude": "Claude",
    "chatgpt": "ChatGPT",
    "cursor": "Cursor",
    "grok": "Grok",
    "xai": "xAI",
    "kubernetes": "Kubernetes",
    "docker": "Docker",
    "postgres": "Postgres",
    "postgresql": "PostgreSQL",
    "sqlite": "SQLite",
    "react": "React",
    "svelte": "Svelte",
    "tauri": "Tauri",
    "ffmpeg": "FFmpeg",
}

CONTRACTION_SUFFIXES = frozenset({"'s", "'t", "'re", "'ve", "'ll", "'d", "'m", "n't"})
PURE_CLOSING_PUNCT = frozenset({".", ",", "?", "!", ";", ":", "..."})

MORA_MODEL_CACHE_ENV = "MORA_MODEL_CACHE"
BASE_EN_MODEL_NAME = "base.en"
BASE_EN_REPO = "Systran/faster-whisper-base.en"
BASE_EN_REVISION = "3d3d5dee26484f91867d81cb899cfcf72b96be6c"
BASE_EN_RESOLVE_BASE = (
    f"https://huggingface.co/{BASE_EN_REPO}/resolve/{BASE_EN_REVISION}"
)


@dataclass(frozen=True)
class ModelFileSpec:
    name: str
    size: int
    sha256: str


BASE_EN_FILES = (
    ModelFileSpec(
        "config.json",
        2227,
        "f3bc3821e9fc76a27bae538e11ae5b677dcdd352b4600429ce7951d398569aeb",
    ),
    ModelFileSpec(
        "model.bin",
        145216508,
        "2a166925539a16005f14ff328359f9b9adb9dc4fb631bb3b227526862e93e2ef",
    ),
    ModelFileSpec(
        "tokenizer.json",
        2128466,
        "929c5252409436dce1b38a75d1abbcb5e132d170d8e324e4e04ed915fa2d22df",
    ),
    ModelFileSpec(
        "vocabulary.txt",
        422309,
        "ff77588746d3a2595d32ab5b69ffd7b95ce2441ac57533cb66fc3eb575a115cf",
    ),
)


class IngestError(RuntimeError):
    """Base error for YouTube ingest worker failures."""


class ValidationError(IngestError, ValueError):
    """Input validation failed at a system boundary."""


class VideoValidationError(ValidationError):
    """A video the learner can replace with a supported one."""

    def __init__(self, code: str, message: str) -> None:
        super().__init__(message)
        self.code = code


class ClipExistsError(IngestError, FileExistsError):
    """Destination clip directory already exists."""


class MediaError(IngestError):
    """Media extraction, download, transcoding, or ASR failure."""


@dataclass(frozen=True)
class WordTok:
    text: str
    start: float
    end: float
    prob: float = 1.0


@dataclass(frozen=True)
class Chapter:
    title: str
    start_sec: int
    end_sec: int


@dataclass(frozen=True)
class HlsSegment:
    url: str
    start_sec: float
    end_sec: float
    duration_sec: float


@dataclass(frozen=True)
class HlsPlaylist:
    init_url: str | None
    segments: list[HlsSegment]


@dataclass(frozen=True)
class ClipSegment:
    id: int
    original_start_ms: int
    original_end_ms: int
    padded_start_ms: int
    padded_end_ms: int
    text: str


class _QuietYdlLogger:
    def debug(self, msg: str) -> None:
        pass

    def warning(self, msg: str) -> None:
        pass

    def error(self, msg: str) -> None:
        if msg:
            print(
                f"yt-dlp error: {_media_error_detail(str(msg))}",
                file=sys.stderr,
                flush=True,
            )


def emit_progress(stage: str, progress_pct: int, **extra: int) -> None:
    payload = json.dumps(
        {"stage": stage, "progress_pct": int(progress_pct), **extra},
        separators=(",", ":"),
    )
    print(f"PROGRESS:{payload}", file=sys.stderr, flush=True)


def validate_youtube_url(url: str) -> str:
    if not isinstance(url, str) or not url:
        raise ValidationError("YouTube URL must be a non-empty string")
    if any(ch.isspace() for ch in url):
        raise ValidationError("YouTube URL must not contain whitespace")

    parsed = urllib.parse.urlsplit(url)
    if parsed.scheme.lower() != "https":
        raise ValidationError(f"YouTube URL must use https:// scheme (got '{parsed.scheme}')")
    if parsed.username is not None or parsed.password is not None:
        raise ValidationError("YouTube URL must not include userinfo")
    if parsed.port not in (None, 443):
        raise ValidationError(f"Unsupported port in YouTube URL: {parsed.port}")

    host = (parsed.hostname or "").lower()
    if host not in ALLOWED_YOUTUBE_HOSTS:
        raise ValidationError(f"Unsupported YouTube host: '{host}'")

    path_parts = [p for p in parsed.path.split("/") if p]
    if host == "youtu.be":
        if len(path_parts) != 1 or not YOUTUBE_ID_RE.match(path_parts[0]):
            raise ValidationError("Invalid youtu.be video URL")
        return url

    if not path_parts:
        raise ValidationError("YouTube URL is missing a video path")

    first = path_parts[0]
    if first == "watch":
        qs = urllib.parse.parse_qs(parsed.query)
        vid = (qs.get("v") or [""])[0]
        if not YOUTUBE_ID_RE.match(vid):
            raise VideoValidationError("single_video", "YouTube watch URL is missing a valid 'v' parameter")
        # Drop playlist/radio params such as list/index so yt-dlp handles this
        # strictly as a single video even if noplaylist is ever overridden.
        return urllib.parse.urlunsplit((
            parsed.scheme.lower(),
            parsed.netloc,
            parsed.path,
            urllib.parse.urlencode({"v": vid}),
            "",
        ))

    if first in ("shorts", "live", "embed", "v"):
        if len(path_parts) < 2 or not YOUTUBE_ID_RE.match(path_parts[1]):
            raise ValidationError(f"YouTube /{first}/ URL is missing a valid video ID")
        return url

    raise VideoValidationError("single_video", "Expected a link to a single YouTube video")


def validate_clip_id(clip_id: str) -> str:
    if not isinstance(clip_id, str) or not CLIP_ID_RE.match(clip_id):
        raise ValidationError(
            f"invalid clip_id '{clip_id}': must match ^[a-z0-9]([a-z0-9-]*[a-z0-9])?$ with len <= 96"
        )
    return clip_id


def sanitize_clip_id(raw: str, max_len: int = 96) -> str:
    if max_len < 1:
        raise ValidationError("max_len must be >= 1")
    slug = re.sub(r"[^a-z0-9]+", "-", str(raw).lower()).strip("-")
    if len(slug) > max_len:
        slug = slug[:max_len].rstrip("-")
    if not slug:
        slug = "clip"[:max_len]
    return slug


def _mmss_compact(sec: int | float) -> str:
    total = max(0, int(sec))
    minutes, seconds = divmod(total, 60)
    return f"{minutes:02d}{seconds:02d}"


def format_mmss(sec: int | float) -> str:
    total = max(0, int(sec))
    minutes, seconds = divmod(total, 60)
    return f"{minutes:02d}:{seconds:02d}"


def format_source(channel: str, start_sec: float, end_sec: float) -> str:
    clean_channel = (channel or "").strip() or "YouTube"
    return f"YouTube · {clean_channel} ({format_mmss(start_sec)}–{format_mmss(end_sec)})"


def make_suggested_clip_id(video_id: str, start_sec: int | float, end_sec: int | float) -> str:
    prefix = "yt-"
    suffix = f"-{_mmss_compact(start_sec)}-{_mmss_compact(end_sec)}"
    budget = max(1, 96 - len(prefix) - len(suffix))
    vid_slug = sanitize_clip_id(video_id, max_len=budget)
    return validate_clip_id(sanitize_clip_id(f"{prefix}{vid_slug}{suffix}", max_len=96))


def validate_import_window(start_sec: float, end_sec: float) -> tuple[float, float]:
    if not (math.isfinite(start_sec) and math.isfinite(end_sec)):
        raise ValidationError("start and end must be finite numbers")
    if start_sec < 0.0:
        raise ValidationError(f"start ({start_sec}) must be >= 0")
    if end_sec <= start_sec:
        raise ValidationError(f"end ({end_sec}) must be greater than start ({start_sec})")
    dur = end_sec - start_sec
    if dur < MIN_CLIP_SEC:
        raise ValidationError(
            f"selected window duration ({dur:.1f}s) must be at least {MIN_CLIP_SEC:.0f}s"
        )
    return float(start_sec), float(end_sec)


def build_probe_result(info: dict[str, Any]) -> dict[str, Any]:
    if info.get("is_live"):
        raise VideoValidationError("live", "Live streams are not supported")

    video_id = str(info.get("id") or "").strip()
    if not YOUTUBE_ID_RE.fullmatch(video_id):
        raise MediaError("yt-dlp metadata missing valid video id")

    raw_dur = info.get("duration")
    try:
        duration_sec = int(round(float(raw_dur))) if raw_dur is not None else 0
    except (TypeError, ValueError) as exc:
        raise MediaError(f"Invalid video duration: {raw_dur!r}") from exc

    if duration_sec <= 0:
        raise ValidationError("Video duration is unavailable")
    if duration_sec < int(MIN_CLIP_SEC):
        raise VideoValidationError(
            "too_short", f"Video duration ({duration_sec}s) is shorter than minimum {int(MIN_CLIP_SEC)}s"
        )

    title = str(info.get("title") or "").strip() or video_id
    channel = str(info.get("channel") or info.get("uploader") or "YouTube").strip() or "YouTube"

    chapters: list[Chapter] = []
    for idx, ch in enumerate(info.get("chapters") or []):
        if not isinstance(ch, dict):
            continue
        raw_s = ch.get("start_time")
        raw_e = ch.get("end_time")
        if raw_s is None or raw_e is None:
            continue
        try:
            s_sec = max(0, min(duration_sec, int(round(float(raw_s)))))
            e_sec = max(0, min(duration_sec, int(round(float(raw_e)))))
        except (TypeError, ValueError):
            continue
        if e_sec <= s_sec:
            continue
        ch_title = str(ch.get("title") or "").strip() or f"Chapter {idx + 1}"
        chapters.append(Chapter(title=ch_title, start_sec=s_sec, end_sec=e_sec))

    chapters.sort(key=lambda c: (c.start_sec, c.end_sec))

    suggested_clip_id = validate_clip_id("yt-full-" + video_id.encode("ascii").hex())
    return {
        "video_id": video_id,
        "title": title,
        "channel": channel,
        "duration_sec": duration_sec,
        "default_start_sec": 0,
        "default_end_sec": duration_sec,
        "suggested_clip_id": suggested_clip_id,
        "chapters": [asdict(c) for c in chapters],
    }


def _parse_base_format_id(format_id: Any) -> int:
    m = re.match(r"^(\d+)", str(format_id or "").strip())
    return int(m.group(1)) if m else 0


def _audio_originality_tier(fmt: dict[str, Any]) -> int:
    note = str(fmt.get("format_note") or "").lower()
    audio_track = fmt.get("audio_track")
    track_str = ""
    track_is_default = False
    if isinstance(audio_track, dict):
        track_is_default = bool(audio_track.get("audioIsDefault"))
        track_str = " ".join(
            str(audio_track.get(k) or "") for k in ("displayName", "id", "name")
        ).lower()
    elif isinstance(audio_track, str):
        track_str = audio_track.lower()

    combined = f"{note} {track_str}"
    is_orig = "original" in combined
    is_default = "default" in combined or track_is_default
    is_dubbed = "dubbed" in combined and not is_orig

    if is_orig:
        return 3
    if is_default and not is_dubbed:
        return 2
    if is_dubbed:
        return 0
    return 1


def _audio_language_tier(fmt: dict[str, Any]) -> int:
    lang = str(fmt.get("language") or "").strip().lower()
    if lang == "en" or lang.startswith("en-") or lang.startswith("en_"):
        return 2
    if not lang:
        note = str(fmt.get("format_note") or "").lower()
        if "english" in note:
            return 2
        return 1
    return 0


def select_best_audio_format(formats: Sequence[dict[str, Any]]) -> dict[str, Any]:
    """
    Selects the best English original audio format, strongly preferring HLS audio
    (`m3u8_native`/`m3u8`) for fast partial segment fetching while preventing
    multi-dub foreign-language tracks from winning on bitrate.
    """
    audio_only: list[dict[str, Any]] = []
    muxed_fallback: list[dict[str, Any]] = []

    for fmt in formats:
        if not isinstance(fmt, dict):
            continue
        ext = str(fmt.get("ext") or "").lower()
        if ext == "mhtml":
            continue
        vcodec = fmt.get("vcodec")
        acodec = fmt.get("acodec")
        protocol = str(fmt.get("protocol") or "").lower()
        is_hls = "m3u8" in protocol

        if vcodec == "none" and (
            (is_hls and acodec != "none")
            or (acodec not in (None, "none", ""))
        ):
            audio_only.append(fmt)
        elif acodec not in (None, "none", ""):
            muxed_fallback.append(fmt)

    candidates = audio_only if audio_only else muxed_fallback
    if not candidates:
        raise MediaError("No audio-capable format found in video metadata")

    def score(fmt: dict[str, Any]) -> tuple[int, int, int, int, int, float, int]:
        lang_tier = _audio_language_tier(fmt)
        orig_tier = _audio_originality_tier(fmt)
        protocol = str(fmt.get("protocol") or "").lower()
        is_hls = 1 if "m3u8" in protocol else 0
        base_id = _parse_base_format_id(fmt.get("format_id"))
        note = str(fmt.get("format_note") or "").lower()
        ext = str(fmt.get("ext") or "").lower()

        if is_hls:
            if base_id == 234 or "high" in note:
                quality_tier = 2
            elif "medium" in note:
                quality_tier = 1
            else:
                quality_tier = 0
            ext_pref = 1
        else:
            quality_tier = 0
            ext_pref = 1 if ext in ("m4a", "webm", "mp4", "opus") else 0

        raw_rate = fmt.get("abr") or fmt.get("tbr") or 0.0
        try:
            bitrate = float(raw_rate)
        except (TypeError, ValueError):
            bitrate = 0.0

        return (lang_tier, orig_tier, is_hls, quality_tier, ext_pref, bitrate, base_id)

    return max(candidates, key=score)


def parse_m3u8_segments(manifest_text: str, base_url: str) -> HlsPlaylist:
    init_url: str | None = None
    segments: list[HlsSegment] = []
    pending_dur: float | None = None
    cursor = 0.0

    for raw_line in manifest_text.splitlines():
        line = raw_line.strip()
        if not line:
            continue
        if line.startswith("#EXT-X-MAP:"):
            m = MAP_URI_RE.search(line)
            if m:
                uri = m.group(1) or m.group(2)
                if uri:
                    init_url = urllib.parse.urljoin(base_url, uri)
            continue
        if line.startswith("#EXTINF:"):
            m = EXTINF_RE.match(line)
            if m:
                pending_dur = float(m.group(1))
            continue
        if line.startswith("#"):
            continue
        if pending_dur is not None:
            seg_url = urllib.parse.urljoin(base_url, line)
            seg_start = cursor
            seg_end = cursor + pending_dur
            segments.append(
                HlsSegment(
                    url=seg_url,
                    start_sec=seg_start,
                    end_sec=seg_end,
                    duration_sec=pending_dur,
                )
            )
            cursor = seg_end
            pending_dur = None

    if not segments:
        raise MediaError("HLS manifest contained no media segments")
    return HlsPlaylist(init_url=init_url, segments=segments)


def pick_hls_segments(
    playlist: HlsPlaylist,
    start_sec: float,
    end_sec: float,
) -> tuple[list[HlsSegment], float]:
    picked = [
        seg for seg in playlist.segments
        if seg.end_sec > start_sec and seg.start_sec < end_sec
    ]
    if not picked:
        raise MediaError(
            f"No HLS segments overlap requested window [{start_sec:.2f}s, {end_sec:.2f}s]"
        )
    trim_offset = max(0.0, start_sec - picked[0].start_sec)
    return picked, trim_offset


_HTTP_ERROR_STATUS_RE = re.compile(
    r"\b(?:HTTP(?:\s+Error|\s+error)?\s+|status(?:\s+code)?\s*[:=]?\s*)([1-5]\d\d)\b",
    re.IGNORECASE,
)


def _http_status_from_text(text: str) -> int | None:
    match = _HTTP_ERROR_STATUS_RE.search(text)
    if not match:
        return None
    code = int(match.group(1))
    return code if 100 <= code <= 599 else None


def _media_error_detail(error: BaseException | str | None) -> str:
    """Return only an actionable error type and HTTP status, never URLs or hosts."""
    if error is None:
        return "unknown error"
    # yt-dlp wraps platform exceptions in TransportError.cause. Windows
    # localizes the message, so retain the exception types and numeric codes.
    chain = []
    seen = set()
    while isinstance(error, (str, BaseException)) and id(error) not in seen:
        seen.add(id(error))
        chain.append(error)
        code = getattr(error, "code", None)
        if isinstance(code, int) and 100 <= code <= 599:
            return f"HTTP {code}"
        status = _http_status_from_text(str(error))
        if status is not None:
            return f"HTTP {status}"
        if isinstance(error, str):
            break
        error = (getattr(error, "cause", None) or error.__cause__
                 or (error.reason if isinstance(error, urllib.error.URLError) else None)
                 or error.__context__)
    lowered = " ".join(map(str, chain)).lower()
    codes = {getattr(e, attr, None) for e in chain for attr in ("errno", "winerror")}
    if (any(isinstance(e, TimeoutError) for e in chain) or codes & {errno.ETIMEDOUT, 10060}
            or "timed out" in lowered or "timeout" in lowered or "[winerror 10060]" in lowered):
        return "timeout"
    if any(x in lowered for x in ("private video", "video unavailable", "video is unavailable")):
        return "video unavailable"
    if "sign in to confirm" in lowered:
        return "forbidden"
    if (errno.ENOSPC in codes
            or any(x in lowered for x in ("no space left on device", "disk full", "[winerror 112]"))):
        return "disk full"
    if any(isinstance(e, PermissionError) for e in chain) or "permission denied" in lowered or "access is denied" in lowered:
        return "permission denied"
    if (any(isinstance(e, (ConnectionError, urllib.error.URLError, http.client.HTTPException)) for e in chain)
            or codes & {errno.ENETUNREACH, errno.EHOSTUNREACH, 10051, 10053, 10054, 10061, 10065}
            or re.search(r"\[winerror (?:10051|10053|10054|10061|10065)\]", lowered)
            or re.search(r"\b\d+ bytes read, \d+ more expected\b", lowered)
            or any(x in lowered for x in ("remote end closed connection", "connection reset",
                                          "connection refused", "network is unreachable",
                                          "name resolution", "failed to resolve", "incomplete read"))):
        return "network error"
    return "download error"


def _http_get_bytes(
    url: str,
    headers: dict[str, str] | None = None,
    timeout: float = 30.0,
    retries: int = 3,
) -> bytes:
    req_headers = dict(headers or {})
    req_headers.setdefault("User-Agent", "Mozilla/5.0")
    last_err: Exception | None = None

    for attempt in range(retries + 1):
        try:
            req = urllib.request.Request(url, headers=req_headers)
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                return resp.read()
        except urllib.error.HTTPError as exc:
            last_err = exc
            if exc.code not in (408, 429, 500, 502, 503, 504) or attempt >= retries:
                break
        except (ValueError, http.client.InvalidURL) as exc:
            last_err = exc
            break
        except (urllib.error.URLError, TimeoutError, OSError, http.client.HTTPException) as exc:
            last_err = exc
            if attempt >= retries:
                break
        time.sleep(0.5 * (2 ** attempt))

    detail = _media_error_detail(last_err)
    raise MediaError(f"Failed to fetch media: {detail}") from None


def is_packaged_app() -> bool:
    return bool(getattr(sys, "frozen", False))


def bundle_dirs() -> list[Path]:
    """Directories that may hold bundled helper executables (PyInstaller onedir)."""
    if not is_packaged_app():
        return []
    dirs: list[Path] = []
    meipass = getattr(sys, "_MEIPASS", None)
    if meipass:
        dirs.append(Path(meipass))
    exe_dir = Path(sys.executable).resolve().parent
    if exe_dir not in dirs:
        dirs.append(exe_dir)
    internal = exe_dir / "_internal"
    if internal not in dirs:
        dirs.append(internal)
    return dirs


def _bundled_tool_path(*names: str) -> str | None:
    for directory in bundle_dirs():
        for name in names:
            candidate = directory / name
            if candidate.is_file():
                return str(candidate)
    return None


def build_ytdl_base_options() -> dict[str, Any]:
    """Options shared by all yt-dlp calls.

    Remote components are explicitly disabled. In packaged builds, the local
    Deno runtime next to the worker executable is used with the bundled EJS
    scripts so YouTube JS challenges solve offline.
    """
    opts: dict[str, Any] = {
        "quiet": True,
        "no_warnings": True,
        "noplaylist": True,
        "remote_components": [],
        "logger": _QuietYdlLogger(),
    }
    deno = _bundled_tool_path("deno.exe", "deno")
    if is_packaged_app():
        if not deno:
            raise MediaError("Bundled Deno executable is missing")
        opts["ffmpeg_location"] = resolve_ffmpeg_exe()
        opts["cachedir"] = False
    if deno:
        opts["js_runtimes"] = {"deno": {"path": deno}}
    return opts


def resolve_ffmpeg_exe() -> str:
    bundled = _bundled_tool_path("ffmpeg.exe", "ffmpeg")
    if bundled:
        return bundled
    if is_packaged_app():
        raise MediaError("Bundled FFmpeg executable is missing")
    try:
        import imageio_ffmpeg  # type: ignore[import-not-found]
        exe = imageio_ffmpeg.get_ffmpeg_exe()
        if exe and Path(exe).is_file():
            return exe
    except Exception:
        pass

    which = shutil.which("ffmpeg")
    if which:
        return which
    raise MediaError("ffmpeg binary not found (checked bundle, imageio_ffmpeg and PATH)")


def _hidden_subprocess_kwargs() -> dict[str, Any]:
    if os.name == "nt":
        flag = getattr(subprocess, "CREATE_NO_WINDOW", 0)
        if flag:
            return {"creationflags": flag}
    return {}


def _run_ffmpeg_to_wav(
    ffmpeg: str,
    src_path: Path,
    wav_path: Path,
    trim_offset: float,
    trim_dur: float | None,
    seek_before_input: bool = False,
) -> None:
    cmd = [ffmpeg, "-y", "-hide_banner", "-loglevel", "error"]
    if trim_dur is None:
        cmd.append("-xerror")
    if seek_before_input and trim_offset > 0.0:
        cmd.extend(["-ss", f"{trim_offset:.3f}"])
    cmd.extend(["-i", str(src_path)])
    if not seek_before_input and trim_offset > 0.0:
        cmd.extend(["-ss", f"{trim_offset:.3f}"])
    if trim_dur is not None:
        cmd.extend(["-t", f"{trim_dur:.3f}"])
    cmd.extend([
        "-vn",
        "-ac", "1",
        "-ar", "16000",
        "-c:a", "pcm_s16le",
        "-map_metadata", "-1",
        str(wav_path),
    ])
    res = subprocess.run(
        cmd,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
        **_hidden_subprocess_kwargs(),
    )
    if res.returncode != 0:
        err_msg = " ".join((res.stderr or res.stdout or "").splitlines()).strip()
        if any(detail in err_msg.lower() for detail in (
            "invalid data found when processing input", "corrupt input packet", "error while decoding stream",
        )):
            _discard_held_downloads()
        raise MediaError(f"ffmpeg conversion failed (exit {res.returncode}): {err_msg}")


def verify_wav_16k_mono(wav_path: Path) -> int:
    if not wav_path.is_file():
        raise MediaError(f"Output WAV missing: {wav_path}")
    try:
        with wave.open(str(wav_path), "rb") as wf:
            channels = wf.getnchannels()
            sampwidth = wf.getsampwidth()
            framerate = wf.getframerate()
            comptype = wf.getcomptype()
            nframes = wf.getnframes()
    except wave.Error as exc:
        raise MediaError(f"Invalid WAV file '{wav_path}': {exc}") from exc

    if channels != 1 or sampwidth != 2 or framerate != 16000 or comptype != "NONE":
        raise MediaError(
            f"Unexpected WAV format: ch={channels}, width={sampwidth}, sr={framerate}, comp={comptype}"
        )
    if nframes <= 0:
        raise MediaError("Output WAV has zero audio frames")
    return int((nframes * 1000) // framerate)


def load_wav_16k(wav_path: Path) -> tuple[Any, int, int]:
    import numpy as np

    duration_ms = verify_wav_16k_mono(wav_path)
    with wave.open(str(wav_path), "rb") as wf:
        sr = wf.getframerate()
        pcm = np.frombuffer(wf.readframes(wf.getnframes()), dtype=np.int16)
    audio = pcm.astype(np.float32) / 32768.0
    return audio, sr, duration_ms


def _download_hls_to_wav(
    chosen: dict[str, Any],
    start_sec: float,
    end_sec: float,
    tmp_dir: Path,
    wav_path: Path,
) -> None:
    manifest_url = str(chosen.get("url") or "").strip()
    if not manifest_url:
        raise MediaError("Selected HLS format missing manifest URL")
    headers = dict(chosen.get("http_headers") or {})

    manifest_bytes = _http_get_bytes(manifest_url, headers=headers)
    manifest_text = manifest_bytes.decode("utf-8", errors="replace")
    playlist = parse_m3u8_segments(manifest_text, manifest_url)
    picked, trim_offset = pick_hls_segments(playlist, start_sec, end_sec)

    init_bytes = b""
    if playlist.init_url:
        init_bytes = _http_get_bytes(playlist.init_url, headers=headers)

    chunk_data: list[bytes | None] = [None] * len(picked)
    with ThreadPoolExecutor(max_workers=8) as pool:
        future_to_idx = {
            pool.submit(_http_get_bytes, seg.url, headers): idx
            for idx, seg in enumerate(picked)
        }
        for fut in as_completed(future_to_idx):
            idx = future_to_idx[fut]
            chunk_data[idx] = fut.result()

    raw_path = tmp_dir / "hls_slice.bin"
    with open(raw_path, "wb") as out:
        if init_bytes:
            out.write(init_bytes)
        for data in chunk_data:
            if data:
                out.write(data)

    emit_progress("downloading", 35)
    ffmpeg = resolve_ffmpeg_exe()
    _run_ffmpeg_to_wav(
        ffmpeg,
        raw_path,
        wav_path,
        trim_offset=trim_offset,
        trim_dur=(end_sec - start_sec),
        seek_before_input=False,
    )


def _regular_cache_path(path: Path, *, directory: bool = False) -> os.stat_result:
    meta = path.lstat()
    expected = stat.S_ISDIR if directory else stat.S_ISREG
    if (not expected(meta.st_mode)
            or getattr(meta, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
            or (not directory and meta.st_nlink != 1)):
        raise OSError("Unsafe download cache path")
    return meta


def _owned_resume_root(root: Path) -> Path | None:
    if not root.is_absolute():
        return None
    try:
        _regular_cache_path(root, directory=True)
        marker = root / ".owner"
        owner = b"com.yucben.mora worker scratch v1\n"
        if _regular_cache_path(marker).st_size == len(owner) and marker.read_bytes() == owner:
            return root
    except OSError:
        pass
    return None


def _resume_root() -> Path | None:
    return _owned_resume_root(Path(os.getenv("MORA_IMPORT_TEMP", "")))


def _fragment_identity(url: str) -> Any:
    # YouTube changes the CDN, expiry and signatures between lookups. Retain
    # the media revision and sequence, including the encoded audio track.
    parsed = urllib.parse.urlsplit(url)
    parts = parsed.path.strip("/").split("/")
    if ((parsed.hostname or "").endswith(".googlevideo.com") and parts[0] == "videoplayback"
            and len(parts) % 2):
        pairs = list(zip(parts[1::2], parts[2::2])) + urllib.parse.parse_qsl(parsed.query, keep_blank_values=True)
        fields = dict(pairs)
        if len(fields) == len(pairs) and all(fields.get(k) for k in ("id", "itag", "sq")):
            # Preserve unknown fields in case they distinguish media revisions.
            session = {
                "sig", "signature", "lsig", "sparams", "lsparams", "expire", "ip", "ipbits",
                "ei", "mh", "mm", "mn", "ms", "mt", "mv", "mvi", "pl", "rms", "initcwndbps",
                "spc", "ns", "bui", "pot", "n", "met", "rn",
            }
            return {k: v for k, v in pairs if k not in session}
    # Unknown schemes must match exactly. Only the final digest goes to disk.
    return url


def _resume_key(info: dict, fragments: list, keep_video: bool) -> str | None:
    if not (info.get("id") and info.get("format_id") and info.get("duration") and fragments):
        return None
    if info.get("is_live") or any(f.get("decrypt_info", {}).get("METHOD") != "NONE" for f in fragments):
        return None
    source = [info.get(k) for k in (
        "id", "format_id", "duration", "ext", "acodec", "vcodec", "language", "format_note",
    )]
    manifest = [(_fragment_identity(f["url"]), f.get("byte_range"), f.get("media_sequence"))
                for f in fragments]
    return hashlib.sha256(json.dumps([1, keep_video, source, manifest], sort_keys=True).encode()).hexdigest()


class _FragmentCache:
    """Append-only records. Neither .part nor yt-dlp's separately updated
    .ytdl can prove which bytes were committed when a worker was killed.
    """

    def __init__(self, root: Path, key: str):
        self.path = root / ("resume-" + key) / "fragments.bin"
        self.key = bytes.fromhex(key)
        self.header = b"Mora HLS v1\n" + self.key
        self.count = 0
        self.file = None
        self.identity = None

    def _digest(self, data: bytes) -> bytes:
        digest = hashlib.sha256(self.key + self.count.to_bytes(8, "big"))
        digest.update(data)
        return digest.digest()

    def restore(self, ctx: dict, total: int) -> None:
        header = self.header
        try:
            self.path.parent.mkdir(mode=0o700, exist_ok=True)
            _regular_cache_path(self.path.parent, directory=True)
            try:
                self.file = self.path.open("x+b")
                self.identity = os.fstat(self.file.fileno())
                self.file.write(header)
            except FileExistsError:
                meta = _regular_cache_path(self.path)
                self.file = self.path.open("r+b")
                if (not os.path.samestat(meta, os.fstat(self.file.fileno()))
                        or self.file.read(len(header)) != header):
                    self.close()
                    return
                self.identity = meta
                if time.time() - meta.st_mtime > 7 * 86400:
                    self.file.truncate(len(header))
        except OSError:
            self.close()
            return

        # Replay a verified prefix into a fresh yt-dlp destination. Stop at
        # the first torn/corrupt record and redownload it and all later ones.
        while self.count < total:
            try:
                start = self.file.tell()
                size = int.from_bytes(self.file.read(4), "big")
                expected = self.file.read(32)
                data = self.file.read(size) if 0 < size <= 32 * 1024**2 else b""
                if not data or len(data) != size or expected != self._digest(data):
                    self.file.seek(start)
                    self.file.truncate()
                    break
            except OSError:
                self.close()
                break
            ctx["dest_stream"].write(data)
            ctx["complete_frags_downloaded_bytes"] += len(data)
            self.count += 1
            ctx["fragment_index"] = self.count

    def append(self, data: bytes, index: int) -> bytes:
        if self.file is not None:
            try:
                if index != self.count + 1 or not 0 < len(data) <= 32 * 1024**2:
                    self.close()
                    return data
                # Leave room for the real download and the next fragment.
                if shutil.disk_usage(self.path.parent).free < 4 * len(data) + 32 * 1024**2:
                    self.discard()
                    return data
                self.file.write(len(data).to_bytes(4, "big") + self._digest(data))
                self.file.write(data)
                self.file.flush()
                self.count += 1
            except OSError as exc:
                if exc.errno == errno.ENOSPC:
                    self.discard()
                else:
                    self.close()
        return data

    def discard(self) -> None:
        self.close()
        if self.identity is None or _owned_resume_root(self.path.parent.parent) is None:
            return
        try:
            _regular_cache_path(self.path.parent, directory=True)
            if not os.path.samestat(self.identity, _regular_cache_path(self.path)):
                return
            with self.path.open("rb") as current:
                if (not os.path.samestat(self.identity, os.fstat(current.fileno()))
                        or current.read(len(self.header)) != self.header):
                    return
            if os.path.samestat(self.identity, _regular_cache_path(self.path)):
                self.path.unlink()
                self.path.parent.rmdir()
        except OSError:
            pass

    def close(self) -> None:
        if self.file is not None:
            try:
                self.file.close()
            except OSError:
                pass
            self.file = None


_held_downloads: ContextVar[list[_FragmentCache] | None] = ContextVar("held_downloads", default=None)


@contextmanager
def _hold_until_publication():
    # A successful HTTP transfer is not yet a durable library entry. Hold all
    # downloaded tracks across conversion, model preparation and the first batch.
    token = _held_downloads.set([])
    try:
        yield
    finally:
        _held_downloads.reset(token)


def _discard_held_downloads() -> None:
    for cache in _held_downloads.get() or ():
        cache.discard()


def _resuming_downloader(root: Path | None, keep_video: bool):
    from yt_dlp import YoutubeDL
    from yt_dlp.downloader import get_suitable_downloader
    from yt_dlp.downloader.hls import HlsFD
    from yt_dlp.networking.exceptions import HTTPError, TransportError

    class ResumingHls(HlsFD):
        def real_download(self, filename, info_dict):
            # Native retries start *after* the playlist has been read. Never
            # retry the entire download when just one fragment fails.
            self.playlist_ready = False
            for attempt in range(3):
                try:
                    return super().real_download(filename, info_dict)
                except (HTTPError, TransportError) as exc:
                    if self.playlist_ready or attempt == 2:
                        raise
                    if isinstance(exc, HTTPError):
                        if exc.status not in (408, 500, 502, 503, 504):
                            raise
                        exc.close()
                    time.sleep(0.5 * (attempt + 1))

        def _prepare_and_start_frag_download(self, ctx, info_dict):
            # Start the progress counter after parsing the fresh playlist.
            self.playlist_ready = True
            self._prepare_frag_download(ctx)

        def download_and_append_fragments(self, ctx, fragments, info_dict, **kwargs):
            key = _resume_key(info_dict, fragments, keep_video)
            cache = _FragmentCache(root, key) if root and key and not kwargs else None
            try:
                if cache:
                    cache.restore(ctx, len(fragments))
                    fragments = fragments[cache.count:]
                    kwargs["pack_func"] = cache.append
                self._start_frag_download(ctx, info_dict)
                success = super().download_and_append_fragments(ctx, fragments, info_dict, **kwargs)
            finally:
                if cache:
                    cache.close()
                ctx["dest_stream"].close()
            if success and cache:
                held = _held_downloads.get()
                if held is None:
                    cache.discard()
                else:
                    held.append(cache)
            return success

    class ResumingYoutubeDL(YoutubeDL):
        def dl(self, name, info, subtitle=False, test=False):
            if (subtitle or test or info.get("requested_formats")
                    or get_suitable_downloader(info, self.params) is not HlsFD):
                return super().dl(name, info, subtitle, test)
            downloader = ResumingHls(self, self.params)
            for hook in self._progress_hooks:
                downloader.add_progress_hook(hook)
            new_info = self._copy_infodict(info)
            if new_info.get("http_headers") is None:
                new_info["http_headers"] = self._calc_headers(new_info)
            return downloader.download(name, new_info, subtitle)

    return ResumingYoutubeDL


def _download_source(url: str, fmt_id: str, tmp_dir: Path, keep_video: bool = False) -> Path:
    import yt_dlp  # type: ignore[import-not-found]

    last_update = time.monotonic()

    def progress(data: dict[str, Any]) -> None:
        nonlocal last_update
        if time.monotonic() - last_update > 10:
            last_update = time.monotonic()
            total = data.get("total_bytes") or data.get("total_bytes_estimate") or 0
            ratio = min(1, (data.get("downloaded_bytes") or 0) / total) if total else 0
            emit_progress("downloading", 15 + int(19 * ratio))

    out_tmpl = str(tmp_dir / "source.%(ext)s")
    opts = build_ytdl_base_options()
    opts.update({
        "noprogress": True,
        "skip_unavailable_fragments": False,
        "hls_prefer_native": True,
        "retries": 2,
        "fragment_retries": 2,
        "retry_sleep_functions": {"http": lambda n: 0.5 * n, "fragment": lambda n: 0.5 * n},
        "progress_hooks": [progress],
        "format": fmt_id,
        "outtmpl": out_tmpl,
    })
    if keep_video:
        opts.update(merge_output_format="mp4", ffmpeg_location=resolve_ffmpeg_exe())
    try:
        try:
            downloader = _resuming_downloader(_resume_root(), keep_video)
        except ImportError:
            downloader = yt_dlp.YoutubeDL
        with downloader(opts) as ydl:
            if ydl.download([url]):
                raise MediaError("Media download failed")
    except Exception as exc:
        raise MediaError(f"Media download failed: {_media_error_detail(exc)}") from None

    downloaded = [
        p for p in sorted(tmp_dir.iterdir())
        if p.is_file() and p.name.startswith("source.") and not p.name.endswith((".part", ".ytdl"))
    ]
    if not downloaded:
        raise MediaError("yt-dlp finished without writing an audio file")

    if len(downloaded) != 1 or (keep_video and downloaded[0].suffix != ".mp4"):
        raise MediaError("Media download did not produce a single complete file")
    return downloaded[0]


def _download_direct_to_wav(
    url: str,
    chosen: dict[str, Any],
    start_sec: float,
    end_sec: float,
    tmp_dir: Path,
    wav_path: Path,
) -> None:
    fmt_id = str(chosen.get("format_id") or "bestaudio")
    media = _download_source(url, fmt_id, tmp_dir)
    emit_progress("downloading", 35)
    ffmpeg = resolve_ffmpeg_exe()
    _run_ffmpeg_to_wav(
        ffmpeg,
        media,
        wav_path,
        trim_offset=start_sec,
        trim_dur=(end_sec - start_sec),
        seek_before_input=True,
    )


def default_model_cache_root() -> Path:
    raw = os.environ.get(MORA_MODEL_CACHE_ENV, "").strip().strip('"')
    if raw:
        return Path(raw).expanduser()
    if os.name == "nt":
        base = os.environ.get("LOCALAPPDATA") or os.environ.get("USERPROFILE")
        if base:
            return Path(base) / "Mora" / "models"
    return Path.home() / ".cache" / "mora" / "models"


def _sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as fh:
        while True:
            chunk = fh.read(1024 * 1024)
            if not chunk:
                break
            digest.update(chunk)
    return digest.hexdigest()


def _model_file_is_valid(path: Path, spec: ModelFileSpec) -> bool:
    try:
        if not path.is_file() or path.stat().st_size != spec.size:
            return False
        return _sha256_file(path).lower() == spec.sha256.lower()
    except OSError:
        return False


def is_model_cache_complete(model_dir: Path) -> bool:
    return all(_model_file_is_valid(model_dir / spec.name, spec) for spec in BASE_EN_FILES)


def _cleanup_stale_model_parts(model_dir: Path) -> None:
    """Remove only leftover temp parts for pinned model files with a random suffix."""
    for spec in BASE_EN_FILES:
        prefix = f"{spec.name}.part-"
        for path in model_dir.glob(f"{prefix}*"):
            suffix = path.name[len(prefix):]
            if not re.fullmatch(r"[a-z0-9_]{8}", suffix):
                continue
            if not path.is_file():
                continue
            try:
                path.unlink()
            except OSError:
                pass


def _model_progress_pct(done_bytes: int, total_bytes: int) -> int:
    if total_bytes <= 0:
        return 49
    pct = 36 + (13 * max(0, int(done_bytes))) // int(total_bytes)
    return max(36, min(49, pct))


def _download_model_file(
    url: str,
    dest: Path,
    spec: ModelFileSpec,
    *,
    timeout: float,
    retries: int,
    retry_delay: float,
    opener: Callable[..., Any],
    sleep: Callable[[float], None],
    on_progress: Callable[[int], None],
) -> None:
    # A failed attempt can reuse only the bytes written by this worker.
    # A server that ignores Range returns 200, so truncate before retrying.
    with tempfile.NamedTemporaryFile(dir=dest.parent, prefix=dest.name + ".part-", delete=False) as out:
        part = Path(out.name)
    last_reported = 0
    try:
        for attempt in range(retries + 1):
            offset = part.stat().st_size
            headers = {"User-Agent": "mora-worker/1.0"}
            if offset:
                headers["Range"] = f"bytes={offset}-"
            req = urllib.request.Request(url, headers=headers)
            try:
                with opener(req, timeout=timeout) as resp:
                    status = getattr(resp, "status", 200)
                    limit = spec.size
                    if status == 206 and offset:
                        value = resp.headers.get("Content-Range", "")
                        match = re.fullmatch(r"bytes (\d+)-(\d+)/(\d+)", value, re.I)
                        if not match:
                            raise MediaError(f"Invalid Content-Range for {spec.name}")
                        start, end, total = map(int, match.groups())
                        if start != offset or total != spec.size or not start <= end < total:
                            raise MediaError(f"Unexpected Content-Range for {spec.name}")
                        limit = end + 1
                    elif status == 200:
                        offset = 0
                    else:
                        raise MediaError(f"Unexpected HTTP {status} for {spec.name}")
                    with part.open("ab" if offset else "wb") as stream:
                        while chunk := resp.read(1024 * 1024):
                            offset += len(chunk)
                            if offset > limit:
                                raise MediaError(f"Model file {spec.name} size mismatch")
                            stream.write(chunk)
                            if offset > last_reported:
                                on_progress(offset)
                                last_reported = offset
                if offset < spec.size:
                    raise OSError(f"Short read for {spec.name}: {offset}/{spec.size} bytes")
                break
            except (OSError, http.client.HTTPException) as exc:
                if isinstance(exc, (PermissionError, FileNotFoundError)) or getattr(exc, "errno", None) in (errno.ENOSPC, errno.EROFS):
                    raise MediaError(f"Cannot write {spec.name} to the model cache: {exc}") from exc
                if isinstance(exc, urllib.error.HTTPError) and exc.code not in (408, 429, 500, 502, 503, 504):
                    raise MediaError(
                        f"Failed to download {spec.name}: HTTP {exc.code}"
                    ) from None
                if attempt >= retries:
                    raise MediaError(
                        f"Failed to download {spec.name} after {attempt + 1} attempts: "
                        f"{_media_error_detail(exc)}"
                    ) from None
                sleep(retry_delay * (2 ** attempt))
        if _sha256_file(part).lower() != spec.sha256.lower():
            raise MediaError(f"Model file {spec.name} sha256 mismatch")
        # A Windows scanner can hold the verified file briefly. Retry the
        # rename without downloading the model a second time.
        for attempt in range(retries + 1):
            try:
                os.replace(part, dest)
                break
            except PermissionError:
                if attempt == retries:
                    raise
                sleep(retry_delay * (2 ** attempt))
    finally:
        part.unlink(missing_ok=True)


def _base_en_model_dir(cache_root: Path) -> Path:
    if cache_root.name.lower() == BASE_EN_MODEL_NAME.lower():
        return cache_root
    if (cache_root / "model.bin").is_file() and is_model_cache_complete(cache_root):
        return cache_root
    return cache_root / BASE_EN_MODEL_NAME


def ensure_base_en_model(
    cache_root: str | os.PathLike[str] | None = None,
    *,
    progress: Callable[[int], None] | None = None,
    timeout: float = 30.0,
    retries: int = 3,
    retry_delay: float = 0.5,
    opener: Callable[..., Any] | None = None,
    sleep: Callable[[float], None] | None = None,
) -> str:
    """Ensure the pinned base.en model is present and verified in the cache.

    Cache layout: <root>/base.en/<pinned files>. A complete cache is reused
    offline without any network access. Incomplete or corrupt entries are
    re-downloaded atomically with timeout retries.
    """
    root = (
        Path(cache_root).expanduser()
        if cache_root is not None and str(cache_root).strip()
        else default_model_cache_root()
    )
    model_dir = _base_en_model_dir(root)
    model_dir.mkdir(parents=True, exist_ok=True)
    _cleanup_stale_model_parts(model_dir)

    total_bytes = sum(spec.size for spec in BASE_EN_FILES)
    last_pct = 35

    def report(done_bytes: int) -> None:
        nonlocal last_pct
        pct = _model_progress_pct(done_bytes, total_bytes)
        if pct > last_pct:
            last_pct = pct
            if progress is not None:
                progress(pct)

    valid_bytes = 0
    missing: list[ModelFileSpec] = []
    for spec in BASE_EN_FILES:
        target = model_dir / spec.name
        if _model_file_is_valid(target, spec):
            valid_bytes += spec.size
        else:
            missing.append(spec)

    if not missing:
        return str(model_dir)

    report(0)
    report(valid_bytes)
    sleep_fn = sleep if sleep is not None else time.sleep
    opener_fn = opener if opener is not None else urllib.request.urlopen
    done_bytes = valid_bytes
    for spec in missing:
        url = f"{BASE_EN_RESOLVE_BASE}/{spec.name}"
        base_bytes = done_bytes

        def on_progress(current: int, base: int = base_bytes) -> None:
            report(base + current)

        _download_model_file(
            url,
            model_dir / spec.name,
            spec,
            timeout=timeout,
            retries=retries,
            retry_delay=retry_delay,
            opener=opener_fn,
            sleep=sleep_fn,
            on_progress=on_progress,
        )
        done_bytes += spec.size
        report(done_bytes)

    if not is_model_cache_complete(model_dir):
        raise MediaError(f"Whisper model cache incomplete after download: {model_dir}")
    report(total_bytes)
    return str(model_dir)


def packaged_model_requested(explicit_model: str | None = None) -> bool:
    if not is_packaged_app():
        return False
    if explicit_model and explicit_model.strip():
        return False
    if os.environ.get("WHISPER_MODEL_DIR", "").strip():
        return False
    return True


def resolve_whisper_model(explicit_model: str | None = None) -> str:
    if explicit_model and explicit_model.strip():
        return explicit_model.strip()
    env_dir = os.environ.get("WHISPER_MODEL_DIR", "").strip()
    if env_dir:
        return env_dir
    return "base.en"


def normalize_word_tokens(words: Sequence[WordTok]) -> list[WordTok]:
    merged: list[WordTok] = []
    for raw in words:
        text = SPLIT_ABBREV_INLINE_RE.sub(r"\1.\2", raw.text.strip())
        if not text:
            continue
        start = max(0.0, float(raw.start))
        end = max(start, float(raw.end))
        prob = float(raw.prob)

        if merged:
            prev = merged[-1]
            # Merge Whisper-split abbreviations like "U" + ".S." or "U." + "S."
            is_dot_abbrev = (
                len(prev.text) == 1
                and prev.text.isalpha()
                and bool(re.match(r"^\.[A-Za-z]\.([A-Za-z]\.)?[,?!;:]*$", text))
            )
            is_us_dc_pair = (
                prev.text in ("U.", "D.", "A.", "P.")
                and bool(re.match(r"^[A-Za-z]\.[,?!;:]*$", text))
            )
            is_attached_suffix = (
                text.lower() in CONTRACTION_SUFFIXES
                or text in PURE_CLOSING_PUNCT
                or (
                    text.startswith("-")
                    and len(text) > 1
                    and not text.startswith("--")
                    and prev.text[-1].isalnum()
                )
                or (
                    text.startswith("&")
                    and len(text) > 1
                    and len(prev.text) <= 2
                    and prev.text.isalpha()
                )
            )
            if is_dot_abbrev or is_us_dc_pair or is_attached_suffix:
                merged[-1] = WordTok(
                    text=prev.text + text,
                    start=prev.start,
                    end=max(prev.end, end),
                    prob=min(prev.prob, prob),
                )
                continue

        merged.append(WordTok(text=text, start=start, end=end, prob=prob))
    return merged


@lru_cache(maxsize=1)
def _whisper_model(model_path: str) -> Any:
    from faster_whisper import WhisperModel  # type: ignore[import-not-found]

    cpu_threads = min(8, os.cpu_count() or 4)
    return WhisperModel(
        model_path,
        device="cpu",
        compute_type="int8",
        cpu_threads=cpu_threads,
    )


def transcribe_wav_local(audio: Any, model_path: str) -> list[WordTok]:
    segs_iter, _info = _whisper_model(model_path).transcribe(
        audio,
        language="en",
        beam_size=5,
        vad_filter=True,
        word_timestamps=True,
    )
    raw_words: list[WordTok] = []
    for seg in segs_iter:
        for w in (seg.words or []):
            text = (w.word or "").strip()
            if text:
                raw_words.append(
                    WordTok(
                        text=text,
                        start=round(float(w.start), 3),
                        end=round(float(w.end), 3),
                        prob=round(float(w.probability), 3),
                    )
                )
    return normalize_word_tokens(raw_words)


def merge_word_overlap(
    previous: Sequence[WordTok],
    following: Sequence[WordTok],
    boundary_sec: float,
    context_sec: float = 2.0,
) -> list[WordTok]:
    """Join chronological ASR batches on a shared word using absolute seconds."""
    def midpoint(word: WordTok) -> float:
        return (word.start + word.end) / 2

    # Compare only the shared audio. Timestamps drift between runs, so choosing
    # ownership by midpoint independently can keep a word twice or omit it.
    left = len(previous)
    while left and midpoint(previous[left - 1]) >= boundary_sec - context_sec:
        left -= 1
    right = 0
    while right < len(following) and midpoint(following[right]) <= boundary_sec + context_sec:
        right += 1
    if left == len(previous) or right == 0:
        return [*previous, *following]

    left_tokens = [_clean_tok(w.text) for w in previous[left:]]
    right_tokens = [_clean_tok(w.text) for w in following[:right]]
    matches = []
    for i, a in enumerate(previous[left:], left):
        token = _clean_tok(a.text)
        for j, b in enumerate(following[:right]):
            if not token or token != _clean_tok(b.text):
                continue
            drift = abs(midpoint(a) - midpoint(b))
            # Separate repetitions, allowing a little jitter even for short words.
            if max(a.start, b.start) >= min(a.end, b.end):
                # An isolated short word can move entirely across the cut.
                # Use a tighter tolerance when the speaker repeats it.
                unique = left_tokens.count(token) == right_tokens.count(token) == 1
                if drift > (0.16 if unique else 0.08):
                    continue
            distance = abs(midpoint(a) - boundary_sec) + abs(midpoint(b) - boundary_sec)
            matches.append((distance + drift, drift, i, j))
    if matches:
        _, _, i, j = min(matches)
        return [*previous[:i + 1], *following[j + 1:]]

    # No common wording. Keep the inner, better-contextualized half of each run.
    return [
        *previous[:left],
        *(w for w in previous[left:] if midpoint(w) < boundary_sec),
        *(w for w in following[:right] if midpoint(w) >= boundary_sec),
        *following[right:],
    ]


def transcribe_recording(wav_path: Path, model_path: str) -> tuple[list[WordTok], Any]:
    """Bound the PCM and Whisper working set. Keep absolute timings and 10 ms RMS."""
    import numpy as np

    words = []
    levels = []
    with wave.open(str(wav_path), "rb") as wav:
        sr, total = wav.getframerate(), wav.getnframes()
        batch = ASR_BATCH_SEC * sr
        for start in range(0, total, batch):
            end = min(start + batch, total)
            left, right = max(0, start - 2 * sr), min(total, end + 2 * sr)
            wav.setpos(left)
            frames = wav.readframes(right - left)
            if len(frames) != 2 * (right - left):
                raise MediaError("Incomplete WAV audio")
            audio = np.frombuffer(frames, dtype="<i2").astype(np.float32) / 32768.0
            levels.append(_compute_frame_rms(audio[start - left:end - left], sr, 10)[0])
            if start:
                emit_progress("transcribing", 50 + int(32 * start / total))
            current = [
                WordTok(word.text, word.start + left / sr,
                        min(word.end + left / sr, total / sr), word.prob)
                for word in transcribe_wav_local(audio, model_path)
                if word.start + left / sr < total / sr
            ]
            words = merge_word_overlap(words, current, start / sr)
    return words, np.concatenate(levels)


def _clean_tok(tok: str) -> str:
    return re.sub(r"^[^a-zA-Z0-9%]+|[^a-zA-Z0-9%]+$", "", tok.strip()).lower()


def _is_terminal_punct(tok: str) -> bool:
    s = tok.strip()
    if not s:
        return False
    if s.lower() in ABBREVS:
        return False
    return s[-1] in ".?!"


def _is_soft_punct(tok: str) -> bool:
    s = tok.strip()
    return bool(s) and s[-1] in ",;:"


def _is_bad_split(prev_w: WordTok, next_w: WordTok) -> bool:
    p = _clean_tok(prev_w.text)
    n = _clean_tok(next_w.text)
    if (p, n) in FORBIDDEN_BIGRAM_SPLITS:
        return True
    if p in DANGLING_END_WORDS and not _is_terminal_punct(prev_w.text) and not _is_soft_punct(prev_w.text):
        return True
    if (
        prev_w.text[:1].isupper()
        and next_w.text[:1].isupper()
        and not _is_terminal_punct(prev_w.text)
        and not _is_soft_punct(prev_w.text)
    ):
        if len(p) > 1 and p != "i":
            return True
    return False


def _boundary_score(words: Sequence[WordTok], idx: int) -> float:
    w = words[idx]
    nw = words[idx + 1]
    gap = max(0.0, nw.start - w.end)
    score = 0.0
    if _is_terminal_punct(w.text):
        score += 100.0
    elif _is_soft_punct(w.text):
        score += 35.0
    if _clean_tok(nw.text) in CLAUSE_STARTERS:
        score += 22.0
    if gap >= 0.40:
        score += 40.0
    elif gap >= 0.22:
        score += 20.0
    elif gap >= 0.12:
        score += 8.0
    if _is_bad_split(w, nw):
        score -= 80.0
    return score


def _compute_frame_rms(audio: Any, sr: int = 16000, frame_ms: int = 10) -> tuple[Any, float]:
    import numpy as np

    step = max(1, int(sr * frame_ms / 1000))
    n_frames = len(audio) // step
    if n_frames == 0:
        return np.zeros(0, dtype=np.float32), frame_ms / 1000.0
    frames = np.asarray(audio[: n_frames * step], dtype=np.float32).reshape(n_frames, step)
    rms = np.sqrt(np.mean(frames ** 2, axis=1) + 1e-12)
    return rms, frame_ms / 1000.0


def segment_words_strategy_d(
    audio: Any,
    words: Sequence[WordTok],
    sr: int = 16000,
    duration_ms: int | None = None,
    rms: Any = None,
) -> list[ClipSegment]:
    """
    Production Strategy D hybrid word-timestamp + clause/pause regrouping +
    acoustic valley snap and midpoint-clamped integer ms padding.
    """
    import numpy as np

    norm_words = normalize_word_tokens(words)
    if not norm_words:
        return []

    if duration_ms is None:
        audio_ms = int((len(audio) * 1000) // sr) if len(audio) > 0 else 0
        last_word_ms = int(round(norm_words[-1].end * 1000))
        duration_ms = max(audio_ms, last_word_ms)

    # Step 1: Base sentences on terminal punctuation or long silence (>= 0.85s)
    sentences: list[list[WordTok]] = []
    cur: list[WordTok] = []
    for i, w in enumerate(norm_words):
        cur.append(w)
        is_last = i == len(norm_words) - 1
        gap = (norm_words[i + 1].start - w.end) if not is_last else 9.9
        if is_last or _is_terminal_punct(w.text) or (gap >= 0.85 and not _is_bad_split(w, norm_words[i + 1])):
            sentences.append(cur)
            cur = []

    # Step 2: Subdivide long sentences (> 18 words or > 8.0s) at highest-scoring boundary
    def subdivide(chunk: list[WordTok]) -> list[list[WordTok]]:
        dur = chunk[-1].end - chunk[0].start
        if len(chunk) <= 18 and dur <= 8.0:
            return [chunk]
        lo = 3
        hi = len(chunk) - 5
        if hi < lo:
            return [chunk]
        best_i: int | None = None
        best_sc = -1e9
        mid = len(chunk) / 2.0
        for idx in range(lo, hi + 1):
            sc = _boundary_score(chunk, idx)
            balance_pen = abs(idx - mid) * 1.2
            tot = sc - balance_pen
            if tot > best_sc:
                best_sc = tot
                best_i = idx
        if best_i is not None and (best_sc > 0 or len(chunk) > 22 or dur > 10.0):
            return subdivide(chunk[: best_i + 1]) + subdivide(chunk[best_i + 1 :])
        return [chunk]

    chunks: list[list[WordTok]] = []
    for sent in sentences:
        chunks.extend(subdivide(sent))

    # Step 3: Merge orphan micro-fragments (< 1.2s or <= 2 words) when gap < 0.55s and within cap
    merged: list[list[WordTok]] = []
    work = [list(c) for c in chunks]
    i = 0
    while i < len(work):
        c = work[i]
        dur = c[-1].end - c[0].start
        is_micro = len(c) <= 2 or dur < 1.2

        can_prev = False
        gap_prev = 999.0
        if is_micro and merged:
            prev = merged[-1]
            gap_prev = c[0].start - prev[-1].end
            comb_dur = c[-1].end - prev[0].start
            can_prev = gap_prev < 0.55 and (len(prev) + len(c) <= 22) and comb_dur <= 9.8

        can_next = False
        gap_next = 999.0
        if is_micro and i + 1 < len(work):
            nxt = work[i + 1]
            gap_next = nxt[0].start - c[-1].end
            comb_dur = nxt[-1].end - c[0].start
            can_next = gap_next < 0.55 and (len(c) + len(nxt) <= 22) and comb_dur <= 9.8

        if can_prev and can_next:
            prev_ends_sent = _is_terminal_punct(merged[-1][-1].text)
            cur_ends_sent = _is_terminal_punct(c[-1].text)
            if prev_ends_sent and not cur_ends_sent:
                work[i + 1] = c + work[i + 1]
            elif gap_next < gap_prev and not cur_ends_sent:
                work[i + 1] = c + work[i + 1]
            else:
                merged[-1] = merged[-1] + c
            i += 1
            continue
        if can_prev:
            merged[-1] = merged[-1] + c
            i += 1
            continue
        if can_next:
            work[i + 1] = c + work[i + 1]
            i += 1
            continue

        merged.append(c)
        i += 1

    # Step 4: Normalize monotonic original ms bounds, then acoustic valley snap + midpoint-clamped padding
    orig_bounds: list[tuple[int, int]] = []
    prev_end_ms = 0
    for ch in merged:
        s_ms = max(0, min(duration_ms, int(round(ch[0].start * 1000))))
        if s_ms < prev_end_ms:
            s_ms = prev_end_ms
        e_ms = max(s_ms, min(duration_ms, int(round(ch[-1].end * 1000))))
        orig_bounds.append((s_ms, e_ms))
        prev_end_ms = e_ms

    dt = 0.01
    if rms is None:
        rms, dt = _compute_frame_rms(audio, sr=sr, frame_ms=10)

    def snap_valley(t_sec: float, window_s: float = 0.05) -> int:
        if len(rms) == 0:
            return int(round(t_sec * 1000))
        lo_f = max(0, int((t_sec - window_s) / dt))
        hi_f = min(len(rms) - 1, int((t_sec + window_s) / dt))
        if hi_f <= lo_f:
            return int(round(t_sec * 1000))
        best_f = lo_f + int(np.argmin(rms[lo_f : hi_f + 1]))
        return int(round(best_f * dt * 1000))

    result: list[ClipSegment] = []
    n = len(merged)
    for idx, ch in enumerate(merged):
        orig_s, orig_e = orig_bounds[idx]
        prev_e = orig_bounds[idx - 1][1] if idx > 0 else 0
        next_s = orig_bounds[idx + 1][0] if idx + 1 < n else duration_ms

        mid_prev = (prev_e + orig_s) // 2 if idx > 0 else 0
        mid_next = (orig_e + next_s) // 2 if idx + 1 < n else duration_ms

        s_pad_sec = max(mid_prev / 1000.0, (orig_s / 1000.0) - 0.10)
        e_pad_sec = min(mid_next / 1000.0, (orig_e / 1000.0) + 0.14)

        s_snap_ms = snap_valley(s_pad_sec, 0.05)
        e_snap_ms = snap_valley(e_pad_sec, 0.05)

        padded_s = max(mid_prev, min(orig_s, s_snap_ms))
        padded_e = min(mid_next, max(orig_e, e_snap_ms))
        padded_s = max(0, min(padded_s, orig_s))
        padded_e = max(orig_e, min(padded_e, duration_ms))

        seg_text = SPLIT_ABBREV_INLINE_RE.sub(r"\1.\2", " ".join(w.text for w in ch))
        result.append(
            ClipSegment(
                id=idx + 1,
                original_start_ms=orig_s,
                original_end_ms=orig_e,
                padded_start_ms=padded_s,
                padded_end_ms=padded_e,
                text=seg_text,
            )
        )
    return result


def _strip_proper_token(raw: str) -> str:
    tok = re.sub(r"^[^A-Za-z0-9]+|[^A-Za-z0-9]+$", "", raw)
    tok = re.sub(r"(?:'|’)s$", "", tok)
    return tok


def extract_proper_nouns(
    segments: Sequence[ClipSegment | str],
    title: str = "",
    channel: str = "",
    max_entries: int = 40,
) -> list[str]:
    texts = [s.text if isinstance(s, ClipSegment) else str(s) for s in segments]
    found: list[str] = []
    seen_lower: set[str] = set()

    def add_candidate(token: str) -> None:
        if len(found) >= max_entries:
            return
        low = token.lower()
        if len(low) < 2 or low in seen_lower or low.isdigit():
            return
        if not any(ch.isalpha() for ch in token):
            return
        seen_lower.add(low)
        found.append(token)

    # 1. Non-sentence-initial capitalized tokens and all-caps acronyms in transcript
    at_sentence_start = True
    for text in texts:
        raw_words = text.split()
        for raw in raw_words:
            # Split slash-joined tokens like CI/CD while tracking terminal punctuation on raw
            parts = raw.split("/")
            for part_idx, part in enumerate(parts):
                cleaned_raw = re.sub(r"^[^A-Za-z0-9'’]+|[^A-Za-z0-9'’]+$", "", part).replace("’", "'")
                if cleaned_raw.lower() in PROPER_NOUN_STOPWORDS or part.strip(",?!;:").lower() in ABBREVS:
                    continue
                tok = _strip_proper_token(part)
                low = tok.lower()
                if not tok or "." in tok or low in PROPER_NOUN_STOPWORDS:
                    continue
                is_acronym = 2 <= len(tok) <= 6 and tok.isupper() and tok.isalpha()
                is_non_initial_cap = (not at_sentence_start or part_idx > 0) and tok[0].isupper()
                if is_acronym or is_non_initial_cap:
                    add_candidate(tok)
            at_sentence_start = _is_terminal_punct(raw)

    # 2. Capitalized names and acronyms from title and channel
    meta_text = f"{title} {channel}".strip()
    for raw in re.split(r"[\s/|·—–,:;()\[\]\"“”]+", meta_text):
        if not raw:
            continue
        cleaned_raw = re.sub(r"^[^A-Za-z0-9'’]+|[^A-Za-z0-9'’]+$", "", raw).replace("’", "'")
        if cleaned_raw.lower() in PROPER_NOUN_STOPWORDS or raw.strip(",?!;:").lower() in ABBREVS:
            continue
        tok = _strip_proper_token(raw)
        low = tok.lower()
        if not tok or "." in tok or low in PROPER_NOUN_STOPWORDS or low in TITLE_EXTRA_STOPWORDS:
            continue
        is_acronym = 2 <= len(tok) <= 6 and tok.isupper() and tok.isalpha()
        is_cap_word = tok[0].isupper() and len(tok) >= 2
        if is_acronym or is_cap_word:
            add_candidate(tok)

    # 3. Known tech terms appearing anywhere in transcript or title (case-insensitive)
    full_blob = " ".join(texts) + " " + title + " " + channel
    for m in re.finditer(r"[A-Za-z][A-Za-z0-9]*", full_blob):
        low = m.group(0).lower()
        canonical = KNOWN_TECH_TERMS.get(low)
        if canonical is not None:
            add_candidate(canonical)

    return found[:max_entries]


def write_clip_atomic(
    clips_dir: Path,
    clip_id: str,
    title: str,
    source: str,
    kind: str,
    duration_ms: int,
    proper_nouns: Sequence[str],
    segments: Sequence[ClipSegment],
    wav_src_path: Path,
    words: Sequence[WordTok] = (),
    youtube: dict[str, Any] | None = None,
    video_path: Path | None = None,
    origin: dict[str, Any] | None = None,
    transcription: dict[str, Any] | None = None,
) -> dict[str, Any]:
    validate_clip_id(clip_id)
    clean_title = title.strip()
    if not clean_title:
        raise ValidationError("clip title must not be empty")
    clean_kind = kind.strip() or "podcast"
    verify_wav_16k_mono(wav_src_path)

    clips_dir = Path(clips_dir)
    clips_dir.mkdir(parents=True, exist_ok=True)
    target_dir = clips_dir / clip_id
    if target_dir.exists():
        raise ClipExistsError(f"clip '{clip_id}' already exists at {target_dir}")

    scratch = _resume_root() if is_packaged_app() else None
    stage_dir = Path(tempfile.mkdtemp(prefix=f".import-{clip_id}.tmp.", dir=scratch or clips_dir))

    clip_detail = {
        "id": clip_id,
        "title": clean_title,
        "source": source,
        "kind": clean_kind,
        "duration_ms": int(duration_ms),
        "proper_nouns": list(proper_nouns),
        "segments": [asdict(s) for s in segments],
    }

    if origin:
        clip_detail["origin"] = origin
        clip_detail["transcript_complete"] = True
    if transcription:
        clip_detail["transcription"] = transcription
        clip_detail["transcript_complete"] = len(transcription["completed"]) * transcription["batch_ms"] >= duration_ms
    if youtube:
        clip_detail["youtube"] = youtube
    if words:
        clip_detail["words"] = [
            {"text": w.text, "start_ms": round(w.start * 1000), "end_ms": round(w.end * 1000)}
            for w in words
        ]

    try:
        shutil.copyfile(wav_src_path, stage_dir / "audio.wav")
        if video_path:
            shutil.move(video_path, stage_dir / "video.mp4")
        (stage_dir / "segments.json").write_text(
            json.dumps(clip_detail, indent=2, ensure_ascii=False) + "\n",
            encoding="utf-8",
        )
        (stage_dir / "blindspots.md").write_text(
            f"# Blind Spots — {clean_title}\n",
            encoding="utf-8",
        )
        if target_dir.exists():
            raise ClipExistsError(f"clip '{clip_id}' already exists at {target_dir}")
        os.rename(stage_dir, target_dir)
    except Exception as exc:
        shutil.rmtree(stage_dir, ignore_errors=True)
        if isinstance(exc, OSError) and target_dir.exists():
            raise ClipExistsError(f"clip '{clip_id}' already exists at {target_dir}") from exc
        raise

    _discard_held_downloads()
    return {
        "id": clip_id,
        "title": clean_title,
        "source": source,
        "kind": clean_kind,
        "duration_ms": int(duration_ms),
        "segment_count": len(segments),
        "blindspot_count": 0,
        **({"youtube": youtube} if youtube else {}),
    }


def _extract_youtube_info(url: str) -> dict[str, Any]:
    import yt_dlp  # type: ignore[import-not-found]

    opts = build_ytdl_base_options()
    opts["skip_download"] = True
    try:
        with yt_dlp.YoutubeDL(opts) as ydl:
            info = ydl.extract_info(url, download=False)
    except Exception as exc:
        raise MediaError(
            f"yt-dlp metadata extraction failed: {_media_error_detail(exc)}"
        ) from None
    if not isinstance(info, dict):
        raise MediaError("yt-dlp returned empty metadata")
    return info


def cmd_probe(args: argparse.Namespace) -> dict[str, Any]:
    url = validate_youtube_url(args.url)
    info = _extract_youtube_info(url)
    return build_probe_result(info)


def _cached_thumbnail(video_id: str) -> str | None:
    # Use a small, fixed YouTube preview. Missing artwork never blocks study.
    limit = 128 * 1024
    try:
        with urllib.request.urlopen(
            f"https://i.ytimg.com/vi/{video_id}/mqdefault.jpg", timeout=5
        ) as response:
            data = response.read(limit + 1)
        if len(data) <= limit and data.startswith(bytes.fromhex("ffd8ff")):
            return "data:image/jpeg;base64," + base64.b64encode(data).decode("ascii")
    except (OSError, http.client.HTTPException):
        pass
    return None


def _transcribe_batch(
    wav_path: Path, model_path: str, start_ms: int, end_ms: int, detail: dict[str, Any],
) -> tuple[list[WordTok], list[ClipSegment]]:
    """Use two seconds of context without revising any published sentence."""
    import numpy as np

    with wave.open(str(wav_path), "rb") as wav:
        left = max(0, start_ms - 2000)
        right = min(detail["duration_ms"], end_ms + 2000)
        wav.setpos(left * 16)
        frames = wav.readframes((right - left) * 16)
        if len(frames) != (right - left) * 32:
            raise MediaError("Incomplete WAV audio")
    audio = np.frombuffer(frames, dtype="<i2").astype(np.float32) / 32768.0
    offset = left / 1000
    words = [
        WordTok(w.text, w.start + offset, min(right / 1000, w.end + offset), w.prob)
        for w in transcribe_wav_local(audio, model_path)
        if w.start + offset < right / 1000
    ]
    # Claim a short word that straddles the cut on the first pass even
    # if its midpoint drifts up to 160 ms across it. For the reverse order
    # (a priority jump), the first published word on the right stays fixed.
    jitter = 0.16
    start, end = start_ms / 1000, end_ms / 1000
    # Anchor to the nearest already published word on each side of this gap.
    before, after = None, None
    for item in detail.get("words", []):
        if item["start_ms"] > end_ms + 2000:
            break
        if item["end_ms"] < start_ms - 2000:
            continue
        w = WordTok(item["text"], item["start_ms"] / 1000, item["end_ms"] / 1000)
        midpoint = (w.start + w.end) / 2
        if midpoint <= start + jitter:
            before = w
        elif midpoint >= end - jitter and after is None:
            after = w
    if before:
        anchor = (before.start + before.end) / 2
        words = [w for w in words if (w.start + w.end) / 2 >= anchor - jitter]
        cut = max(start, anchor + 0.001)
        words = merge_word_overlap([before], words, cut)[1:]
    if after:
        anchor = (after.start + after.end) / 2
        earlier = [w for w in words if (w.start + w.end) / 2 < anchor - jitter]
        edge = [w for w in words if abs((w.start + w.end) / 2 - anchor) <= jitter]
        joined = merge_word_overlap(edge, [after], min(end, anchor))
        # The join can keep the new copy of the matching word. In either
        # case the last word belongs to the previously published batch.
        words = earlier + joined[:-1]

    owned = []
    for w in words:
        if not start - jitter <= (w.start + w.end) / 2 < end + jitter:
            continue
        a = max(before.end, w.start) if before else w.start
        b = min(after.start, w.end) if after else w.end
        if b > a:
            owned.append(WordTok(w.text, a, b, w.prob))
    local = [WordTok(w.text, w.start - offset, w.end - offset, w.prob) for w in owned]
    segments = segment_words_strategy_d(audio, local, duration_ms=right - left)
    # Reserve an ID range for each batch, independent of its arrival order.
    absolute = [
        ClipSegment(start_ms + s.id, left + s.original_start_ms, left + s.original_end_ms,
                    left + s.padded_start_ms, left + s.padded_end_ms, s.text)
        for s in segments
    ]
    return owned, absolute


def _validate_source(target: Path) -> None:
    # lstat also exposes Windows junctions and other reparse points.
    for path in (target.parent, target, target / "segments.json", target / "audio.wav"):
        meta = path.lstat()
        expected = stat.S_ISDIR if path in (target.parent, target) else stat.S_ISREG
        if not expected(meta.st_mode) or getattr(meta, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise ValidationError("Invalid transcription source")


def _publish_snapshot(target: Path, detail: dict[str, Any]) -> None:
    output = tempfile.NamedTemporaryFile(
        mode="w", encoding="utf-8", delete=False, dir=target.parent, prefix=".transcribing-",
    )
    temporary = Path(output.name)
    try:
        with output:
            json.dump(detail, output, ensure_ascii=False)
            output.flush()
            os.fsync(output.fileno())
        if (target / ".mora-trashed-v1").exists():
            raise MediaError("Video moved to Trash")
        _validate_source(target)
        temporary.replace(target / "segments.json")
    finally:
        temporary.unlink(missing_ok=True)


def transcribe_source(
    clips_dir: Path, detail: dict[str, Any], wav_path: Path, model_path: str,
    video_path: Path | None = None,
) -> dict[str, Any]:
    """Publish media with the first playable batch, then commit one JSON per batch."""
    target = clips_dir / detail["id"]
    published = "transcription" in detail
    schedule = detail.setdefault("transcription", {"batch_ms": ASR_BATCH_SEC * 1000, "completed": []})
    step = schedule["batch_ms"]
    duration = detail["duration_ms"]
    if not isinstance(step, int) or step <= 0 or step > ASR_BATCH_SEC * 1000:
        raise ValidationError("Invalid transcription batch size")
    pending = set(range(math.ceil(duration / step)))
    finished = set(schedule["completed"])
    if not finished.issubset(pending):
        raise ValidationError("Invalid transcription checkpoint")
    pending -= finished
    while pending:
        if published:
            _validate_source(target)
        if (target / ".mora-trashed-v1").exists():
            raise MediaError("Video moved to Trash")
        try:
            practice = target / ".mora-practice-v1.json"
            data = json.loads(practice.read_text(encoding="utf-8")) if practice.is_file() and not practice.is_symlink() else {}
            ms = data.get("priority_ms") if isinstance(data, dict) and "mora_practice_v1" in data else None
            priority = ms // step if isinstance(ms, int) else None
        except (OSError, ValueError):
            priority = None
        index = priority if priority in pending else min(pending)
        start = index * step
        end = min(duration, start + step)
        words, segments = _transcribe_batch(wav_path, model_path, start, end, detail)
        pending.remove(index)
        finished.add(index)
        schedule["completed"] = sorted(finished)
        detail["transcript_complete"] = not pending
        percent = 50 + 49 * len(finished) // (len(finished) + len(pending))
        if not published and not segments:
            emit_progress("transcribing", percent)
            continue

        if not published:
            write_clip_atomic(
                clips_dir=clips_dir, clip_id=detail["id"], title=detail["title"],
                source=detail["source"], kind=detail["kind"], duration_ms=duration,
                proper_nouns=extract_proper_nouns(segments, detail["title"], detail["youtube"]["channel"]),
                segments=segments, wav_src_path=wav_path, words=words, youtube=detail["youtube"],
                video_path=video_path, origin=detail["origin"], transcription=schedule,
            )
            detail = json.loads((target / "segments.json").read_text(encoding="utf-8"))
            schedule = detail["transcription"]
            published = True
            wav_path = target / "audio.wav"
        else:
            detail.setdefault("words", []).extend(
                {"text": w.text, "start_ms": round(w.start * 1000), "end_ms": round(w.end * 1000)}
                for w in words
            )
            detail["words"].sort(key=lambda w: w["start_ms"])
            detail["segments"].extend(asdict(s) for s in segments)
            detail["segments"].sort(key=lambda s: s["original_start_ms"])
            nouns = extract_proper_nouns(segments, detail["title"], detail["youtube"]["channel"])
            detail["proper_nouns"] = sorted(set(detail.get("proper_nouns", [])).union(nouns))
            _publish_snapshot(target, detail)
        emit_progress("transcribing", percent, published_batches=len(finished))

    if not published:
        raise MediaError("No speech detected in the audio")
    return {
        **{key: detail[key] for key in ("id", "title", "source", "kind", "duration_ms", "youtube")},
        "segment_count": len(detail["segments"]), "blindspot_count": 0,
    }


def cmd_resume(args: argparse.Namespace) -> dict[str, Any]:
    clips_dir = Path(args.clips_dir)
    target = clips_dir / validate_clip_id(args.clip_id)
    _validate_source(target)
    detail = json.loads((target / "segments.json").read_text(encoding="utf-8"))
    wav_path = target / "audio.wav"
    if (detail["id"] != args.clip_id or not detail.get("youtube") or not detail.get("transcription")
            or verify_wav_16k_mono(wav_path) != detail["duration_ms"]):
        raise ValidationError("Invalid transcription checkpoint")
    if packaged_model_requested():
        model = ensure_base_en_model(progress=lambda pct: emit_progress("model", pct))
    else:
        model = resolve_whisper_model()
    return transcribe_source(clips_dir, detail, wav_path, model)


def cmd_import(args: argparse.Namespace) -> dict[str, Any]:
    url = validate_youtube_url(args.url)
    clip_id = validate_clip_id(args.clip_id)
    if args.video_id is None:
        if args.start is None or args.end is None or args.keep_video:
            raise ValidationError("Expected --video-id or a start/end window")
        start_sec, end_sec = validate_import_window(args.start, args.end)
    elif args.start is not None or args.end is not None:
        raise ValidationError("Whole videos cannot specify a clip window")
    title = args.title.strip()
    if not title:
        raise ValidationError("--title must not be empty")
    kind = (args.kind or "podcast").strip() or "podcast"
    clips_dir = Path(args.clips_dir)

    target_dir = clips_dir / clip_id
    if target_dir.exists():
        raise ClipExistsError(f"clip '{clip_id}' already exists at {target_dir}")

    info = _extract_youtube_info(url)
    if info.get("is_live"):
        raise VideoValidationError("live", "Live streams are not supported")
    channel = str(info.get("channel") or info.get("uploader") or "YouTube").strip() or "YouTube"

    youtube = None
    vid_dur_raw = info.get("duration")
    if args.video_id is not None:
        probe = build_probe_result(info)
        if probe["video_id"] != args.video_id:
            raise ValidationError("YouTube video changed after lookup")
        url = f"https://www.youtube.com/watch?v={args.video_id}"
        thumbnail = str(info.get("thumbnail") or "")
        youtube = {
            **{k: probe[k] for k in ("video_id", "title", "channel", "duration_sec", "chapters")},
            "url": url,
            "thumbnail": thumbnail if thumbnail.startswith("https://") else None,
            "thumbnail_data": _cached_thumbnail(args.video_id),
            "has_video": args.keep_video,
        }
    elif vid_dur_raw is not None:
        vid_dur = float(vid_dur_raw)
        if start_sec >= vid_dur:
            raise ValidationError(f"start ({start_sec}s) exceeds video duration ({vid_dur:.1f}s)")
        if end_sec > vid_dur + 1.0:
            raise ValidationError(f"end ({end_sec}s) exceeds video duration ({vid_dur:.1f}s)")
        end_sec = min(end_sec, vid_dur)
        if end_sec - start_sec < MIN_CLIP_SEC:
            raise ValidationError(
                f"clamped window ({end_sec - start_sec:.1f}s) is shorter than minimum {MIN_CLIP_SEC:.0f}s"
            )

    formats = info.get("formats") or []
    chosen = select_best_audio_format(formats)
    protocol = str(chosen.get("protocol") or "").lower()

    emit_progress("downloading", 15)
    scratch = _resume_root() if is_packaged_app() else None
    with _hold_until_publication(), tempfile.TemporaryDirectory(
        prefix=f"ingest-{clip_id}-", dir=scratch, ignore_cleanup_errors=True
    ) as tmp_str:
        tmp_dir = Path(tmp_str)
        wav_path = tmp_dir / "audio.wav"
        video_path = None
        if youtube:
            fmt = str(chosen.get("format_id") or "bestaudio")
            if args.keep_video:
                if chosen.get("vcodec") == "none":
                    fmt = f"bestvideo[ext=mp4]+{fmt}/best[ext=mp4]"
                elif chosen.get("ext") != "mp4":
                    fmt = "best[ext=mp4]"
            media = _download_source(url, fmt, tmp_dir, args.keep_video)
            emit_progress("downloading", 35)
            _run_ffmpeg_to_wav(resolve_ffmpeg_exe(), media, wav_path, 0, None)
            if args.keep_video:
                video_path = media
            else:
                media.unlink()
        elif "m3u8" in protocol:
            _download_hls_to_wav(chosen, start_sec, end_sec, tmp_dir, wav_path)
        else:
            _download_direct_to_wav(url, chosen, start_sec, end_sec, tmp_dir, wav_path)

        duration_ms = verify_wav_16k_mono(wav_path)
        if youtube and duration_ms + 1000 < float(vid_dur_raw) * 1000:
            _discard_held_downloads()
            raise MediaError("Downloaded audio is shorter than the source")

        model_path: str | None = None
        if packaged_model_requested(args.whisper_model):
            model_path = ensure_base_en_model(
                progress=lambda pct: emit_progress("model", pct)
            )

        emit_progress("transcribing", 50)
        if model_path is None:
            model_path = resolve_whisper_model(args.whisper_model)
        if youtube and duration_ms > ASR_BATCH_SEC * 1000:
            return transcribe_source(clips_dir, {
                "id": clip_id, "title": title, "source": f"YouTube · {channel}", "kind": kind,
                "duration_ms": duration_ms, "youtube": youtube,
                "origin": {"source_id": f"youtube:{info['id']}", "offset_ms": 0},
            }, wav_path, model_path, video_path)
        words, rms = transcribe_recording(wav_path, model_path)
        if not words:
            raise MediaError("No speech detected in the audio")

        emit_progress("segmenting", 82)
        segments = segment_words_strategy_d(None, words, duration_ms=duration_ms, rms=rms)
        if not segments:
            raise MediaError("Segmentation produced zero segments")
        proper_nouns = extract_proper_nouns(segments, title=title, channel=channel)

        emit_progress("writing", 95)
        source = f"YouTube · {channel}" if youtube else format_source(channel, start_sec, end_sec)
        meta = write_clip_atomic(
            clips_dir=clips_dir,
            clip_id=clip_id,
            title=title,
            source=source,
            kind=kind,
            duration_ms=duration_ms,
            proper_nouns=proper_nouns,
            segments=segments,
            wav_src_path=wav_path,
            words=words,
            youtube=youtube,
            video_path=video_path,
            origin={
                "source_id": f"youtube:{info['id']}",
                "offset_ms": 0 if youtube else round(start_sec * 1000),
            } if info.get("id") else None,
        )
    return meta


def cmd_self_test(args: argparse.Namespace) -> dict[str, Any]:
    wav_path = Path(args.wav)
    if not wav_path.is_file():
        raise ValidationError(f"self-test WAV file not found: {wav_path}")

    started = time.perf_counter()
    audio, sr, duration_ms = load_wav_16k(wav_path)
    wav_load_ms = int(round((time.perf_counter() - started) * 1000))

    model_started = time.perf_counter()
    explicit_model = getattr(args, "whisper_model", None)
    if packaged_model_requested(explicit_model):
        model_path = ensure_base_en_model(
            progress=lambda pct: emit_progress("model", pct)
        )
    else:
        model_path = resolve_whisper_model(explicit_model)
    model_prepare_ms = int(round((time.perf_counter() - model_started) * 1000))

    transcribe_started = time.perf_counter()
    words = transcribe_wav_local(audio, model_path)
    transcribe_ms = int(round((time.perf_counter() - transcribe_started) * 1000))
    if not words:
        raise MediaError("Self-test transcription produced no words")

    total_ms = int(round((time.perf_counter() - started) * 1000))
    text = " ".join(w.text for w in words)
    real_time_factor = round(transcribe_ms / max(1, int(duration_ms)), 4)
    measurements = {
        "wav_duration_ms": int(duration_ms),
        "sample_rate": int(sr),
        "word_count": len(words),
        "wav_load_ms": wav_load_ms,
        "model_prepare_ms": model_prepare_ms,
        "transcribe_ms": transcribe_ms,
        "total_ms": total_ms,
        "real_time_factor": real_time_factor,
    }
    return {
        "status": "ok",
        "text": text,
        "words": [
            {
                "text": w.text,
                "start": round(float(w.start), 3),
                "end": round(float(w.end), 3),
                "prob": round(float(w.prob), 3),
            }
            for w in words
        ],
        "wav": str(wav_path),
        "model": str(model_path),
        "first_word_start_sec": round(float(words[0].start), 3),
        "last_word_end_sec": round(float(words[-1].end), 3),
        "measurements": measurements,
        **measurements,
    }


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="ingest_worker.py",
        description="Isolated YouTube ingest & local Whisper ASR worker",
    )
    sub = parser.add_subparsers(dest="command", required=True)

    p_probe = sub.add_parser("probe", help="Probe YouTube video metadata and chapters")
    p_probe.add_argument("--url", required=True, help="HTTPS YouTube video URL")

    p_import = sub.add_parser("import", help="Download, transcribe, segment, and save a video")
    p_import.add_argument("--url", required=True, help="HTTPS YouTube video URL")
    p_import.add_argument("--video-id", help="Original ID from probe for a whole video")
    p_import.add_argument("--keep-video", action="store_true")
    p_import.add_argument("--start", type=float, help="Start offset in seconds")
    p_import.add_argument("--end", type=float, help="End offset in seconds")
    p_import.add_argument("--clip-id", required=True, help="Validated ClipId slug")
    p_import.add_argument("--title", required=True, help="Display title for the clip")
    p_import.add_argument("--clips-dir", required=True, help="Target clips root directory")
    p_import.add_argument("--kind", default="podcast", help="Clip kind (default: podcast)")
    p_import.add_argument("--whisper-model", default=None, help="Override Whisper model path/name")

    resume = sub.add_parser("resume", help="Continue local transcription from the last published batch")
    resume.add_argument("--clip-id", required=True)
    resume.add_argument("--clips-dir", required=True)

    p_self = sub.add_parser(
        "self-test",
        help="Transcribe a controlled WAV with the real model and emit JSON text + measurements",
    )
    p_self.add_argument("--wav", required=True, help="Path to a 16 kHz mono 16-bit PCM WAV file")
    p_self.add_argument("--whisper-model", default=None, help="Override Whisper model path/name")
    return parser


def main(argv: Sequence[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        if args.command == "probe":
            result = cmd_probe(args)
        elif args.command == "import":
            result = cmd_import(args)
        elif args.command == "resume":
            result = cmd_resume(args)
        elif args.command == "self-test":
            result = cmd_self_test(args)
        else:
            raise ValidationError(f"Unknown command: {args.command}")
    except IngestError as exc:
        print(f"ERROR: {exc}", file=sys.stderr, flush=True)
        # The host consumes the last diagnostic line in both probe and import.
        if isinstance(exc, VideoValidationError):
            print(f"ERROR_CODE:{exc.code}", file=sys.stderr, flush=True)
        return 1
    except Exception as exc:
        print(f"ERROR: unexpected failure: {exc}", file=sys.stderr, flush=True)
        return 1

    print(json.dumps(result, ensure_ascii=False), flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
