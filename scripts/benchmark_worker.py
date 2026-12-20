"""Measure a packaged Windows worker against a fixed public speech sample."""

import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
import urllib.request
import wave

import psutil

URL = ("https://raw.githubusercontent.com/ggml-org/whisper.cpp/"
       "c331e9ca30b539cb5104150cabd654b6d6cd011c/samples/jfk.wav")
SHA256 = "59dfb9a4acb36fe2a2affc14bacbee2920ff435cb13cc314a08c13f66ba7860e"
REFERENCE = ("and so my fellow americans ask not what your country can do for you "
             "ask what you can do for your country").split()


def distance(reference, actual):
    row = list(range(len(actual) + 1))
    for i, word in enumerate(reference, 1):
        previous, row = row, [i]
        for j, candidate in enumerate(actual, 1):
            row.append(min(previous[j] + 1, row[j - 1] + 1,
                           previous[j - 1] + (word != candidate)))
    return row[-1]


def measure(command, env, snapshot=None):
    # The one-batch resume replaces its empty checkpoint atomically. Poll
    # metadata only so a reader never blocks the rename on Windows.
    if snapshot:
        empty_size = snapshot.stat().st_size
    published = None
    start = time.perf_counter()
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        with subprocess.Popen(command, env=env, stdout=out, stderr=err) as child:
            peak = 0
            try:
                process = psutil.Process(child.pid)
                while child.poll() is None:
                    try:
                        peak = max(peak, process.memory_info().rss)
                    except psutil.NoSuchProcess:
                        break
                    if snapshot and published is None and snapshot.stat().st_size != empty_size:
                        published = round(time.perf_counter() - start, 3)
                    if time.perf_counter() - start > 1800:
                        raise TimeoutError(command)
                    time.sleep(0.02)
            finally:
                if child.poll() is None:
                    child.kill()
            code = child.wait()
        seconds = round(time.perf_counter() - start, 3)
        out.seek(0)
        err.seek(0)
        if code:
            raise RuntimeError(err.read().decode("utf-8", errors="replace")[-1000:])
        stats = dict(seconds=seconds, peak_rss_bytes=peak)
        if snapshot:
            stats["first_sentence_seconds"] = published if published is not None else seconds
        return out.read(), stats


def measure_resume(exe, env, clip, duration_ms):
    snapshot = clip / "segments.json"
    snapshot.write_text(json.dumps({
        "id": clip.name, "title": "JFK", "source": "Sample", "kind": "podcast",
        "youtube": {
            "video_id": "fixture0001", "url": "https://youtu.be/fixture0001",
            "title": "JFK", "channel": "Sample", "has_video": False,
            "duration_sec": (duration_ms + 999) // 1000,
        },
        "duration_ms": duration_ms, "transcript_complete": False,
        "words": [], "segments": [], "proper_nouns": [],
        "transcription": {"batch_ms": duration_ms, "completed": []},
    }), encoding="utf-8")
    _, stats = measure([exe, "resume", "--clips-dir", clip.parent, "--clip-id", clip.name],
                       env, snapshot)
    segments = json.loads(snapshot.read_text(encoding="utf-8"))["segments"]
    if not segments or not segments[0]["text"].strip():
        raise ValueError("No first sentence published")
    first = segments[0]
    if not 0 <= first["padded_start_ms"] < first["padded_end_ms"] <= duration_ms:
        raise ValueError("First sentence audio outside sample")
    print("Local WAV to first published sentence including model download", json.dumps(stats))


def benchmark(exe):
    with tempfile.TemporaryDirectory(prefix="Mora 测试 ") as tmp:
        root = Path(tmp)
        clip = root / "jfk"
        clip.mkdir()
        sample = clip / "audio.wav"
        with urllib.request.urlopen(URL, timeout=30) as response:
            sample.write_bytes(response.read(400000))
        if hashlib.sha256(sample.read_bytes()).hexdigest() != SHA256:
            raise ValueError("Unexpected sample digest")
        media_bytes = sample.stat().st_size
        print("Sample media bytes", media_bytes)
        cache = root / "models"
        env = dict(os.environ, MORA_MODEL_CACHE=str(cache))
        env.pop("WHISPER_MODEL_DIR", None)
        print("Startup", measure([exe, "--help"], env)[1])
        # Exercise the production batch path first with an empty model cache.
        with wave.open(str(sample), "rb") as audio:
            duration_ms = audio.getnframes() * 1000 // audio.getframerate()
        measure_resume(exe, env, clip, duration_ms)
        env.update(HF_HUB_OFFLINE="1", HTTPS_PROXY="http://127.0.0.1:1",
                   HTTP_PROXY="http://127.0.0.1:1", NO_PROXY="")
        for mode in ("offline", "offline repeat"):
            output, stats = measure([exe, "self-test", "--wav", sample], env)
            result = json.loads(output)
            tokens = re.findall("[a-z']+", result["text"].lower())
            stats["model_prepare_ms"] = result["model_prepare_ms"]
            stats["transcribe_ms"] = result["transcribe_ms"]
            stats["word_errors"] = distance(REFERENCE, tokens)
            stats["reference_words"] = len(REFERENCE)
            stats["cache_bytes"] = sum(p.stat().st_size for p in cache.rglob("*") if p.is_file())
            print(mode, json.dumps(stats), result["text"])
            if not stats["cache_bytes"] or stats["word_errors"] > 3:
                raise ValueError("Check the model cache and transcript")
        return stats["cache_bytes"], media_bytes


if __name__ == "__main__":
    benchmark(Path(sys.argv[1]).resolve(strict=True))
