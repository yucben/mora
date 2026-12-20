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


def measure(command, env):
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
        return out.read(), dict(seconds=seconds, peak_rss_bytes=peak)


def benchmark(exe):
    with tempfile.TemporaryDirectory(prefix="Mora 测试 ") as tmp:
        root = Path(tmp)
        sample = root / "jfk.wav"
        with urllib.request.urlopen(URL, timeout=30) as response:
            sample.write_bytes(response.read(400000))
        if hashlib.sha256(sample.read_bytes()).hexdigest() != SHA256:
            raise ValueError("Unexpected sample digest")
        cache = root / "models"
        env = dict(os.environ, MORA_MODEL_CACHE=str(cache))
        env.pop("WHISPER_MODEL_DIR", None)
        print("Startup", measure([exe, "--help"], env)[1])
        for mode in ("cold", "warm"):
            if mode == "warm":
                env.update(HF_HUB_OFFLINE="1", HTTPS_PROXY="http://127.0.0.1:1",
                           HTTP_PROXY="http://127.0.0.1:1", NO_PROXY="")
            output, stats = measure([exe, "self-test", "--wav", sample], env)
            result = json.loads(output)
            tokens = re.findall("[a-z']+", result["text"].lower())
            stats["transcribe_ms"] = result["transcribe_ms"]
            stats["word_errors"] = distance(REFERENCE, tokens)
            stats["reference_words"] = len(REFERENCE)
            stats["cache_bytes"] = sum(p.stat().st_size for p in cache.rglob("*") if p.is_file())
            print(mode, json.dumps(stats), result["text"])
            if not stats["cache_bytes"] or stats["word_errors"] > 3:
                raise ValueError("Check the model cache and transcript")
        return stats["cache_bytes"]


if __name__ == "__main__":
    benchmark(Path(sys.argv[1]).resolve(strict=True))
