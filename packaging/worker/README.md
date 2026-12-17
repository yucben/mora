# mora-worker Windows packaging

Build the Windows x64 onedir worker from the repository root with Python 3.12:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File packaging\worker\build.ps1
```

`build.ps1` creates an isolated venv under `packaging/worker/.venv`, installs
`requirements-worker.lock` with hashes, collects dependency license files, and
emits `src-tauri/worker/mora-worker.exe` (PyInstaller onedir with hidden
console and UTF-8 mode). The bundle includes:

- `ffmpeg.exe` (from the pinned `imageio-ffmpeg` wheel)
- `yt-dlp` with `yt-dlp-ejs` solver scripts and a local `deno.exe` runtime;
  `remote_components` is explicitly disabled in the worker
- `faster-whisper` CPU runtime and its native dependencies
- `licenses/` with `THIRD_PARTY_NOTICES.txt` and dependency license texts

At runtime the packaged worker caches the pinned `base.en` model (source and
SHA-256 fixed in `scripts/ingest_worker.py`) under `MORA_MODEL_CACHE`:

- complete cache is verified and reused offline
- downloads go through `<MORA_MODEL_CACHE>/base.en/` with size/SHA-256 checks,
  timeout retries, and atomic rename
- import progress emits `PROGRESS` lines with `stage=model` percentages 36-49
  before `stage=transcribing` at 50

Self-test (for CI) using a controlled 16 kHz mono WAV:

```powershell
src-tauri\worker\mora-worker.exe self-test --wav C:\path\to\controlled.wav
```

It writes one JSON object to stdout with `text`, `word_count`, `words`,
`wav_duration_ms`, `measurements`, and timing fields (`wav_load_ms`,
`model_prepare_ms`, `transcribe_ms`, `total_ms`, `real_time_factor`).
`build.ps1 -SelfTestWav <path>` runs this check right after building.
