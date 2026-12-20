# Windows desktop preview

Mora uses a single Tauri 2 window on Windows x64. WebView2 loads the bundled UI from a private HTTPS origin. Requests under `/api/` run through the same Rust router as the browser version. The desktop app listens on no TCP port.

## Build

Use a Windows x64 developer machine with the Visual Studio C++ build tools, Windows SDK, stable Rust MSVC, Python 3.12 x64, Node.js 24 and WebView2. From the repository root in PowerShell, run

```powershell
cargo test --workspace --locked
.\packaging\worker\build.ps1
python packaging/worker/package.py
npx --yes @tauri-apps/cli@2.13.1 build --bundles nsis --ci -- --locked
```

The installer is under `src-tauri/target/release/bundle/nsis/`. The [Windows workflow](../.github/workflows/windows.yml) installs the result under a path with spaces and Chinese characters. On the disposable runner, [the smoke test](../scripts/verify_windows.py) drives WebView2 with a generated clip and virtual microphone, saves a note and checks it after a restart. It uses a temporary debugging port on that runner. Production launches do not set debugging flags.

For a test build, compare the SHA-256 printed by the workflow with the hash of the extracted file.

```powershell
Get-FileHash .\Mora_*_x64-setup.exe -Algorithm SHA256
```

## Import and offline practice

The small installer embeds a manifest for a separate [tools package](../packaging/worker/) containing the CPU transcriber, Python runtime, FFmpeg, yt-dlp, EJS and Deno. The GitHub preview has no public release mirror. Extract `mora-worker.tar.xz` from the matching **Mora-import-tools-windows-x64** artifact into `%USERPROFILE%\Downloads`. Keep the tar.xz file intact. The first new video lookup verifies the package, extracts it into private staging, checks every file and publishes it atomically. Reopening a saved video skips preparation.

For a managed deployment set `MORA_WORKER_MIRROR` to the HTTPS URL of this exact archive at build time. `MORA_WORKER_SOURCE` at runtime can point to an HTTPS URL or absolute local archive path. An interrupted transfer can be retried by probing again. A changed or damaged worker is preserved in an unverified directory when replaced. Settings lets the learner remove a verified copy. Reuse the same `worker-package` directory on UI-only updates to keep the same tool identity. CI caches this directory by worker inputs and measures first use separately from updates.

To build the previous full offline-tools installer after running `build.ps1`, set `$env:MORA_BUNDLE_WORKER = '1'` and pass `--config packaging/worker/full.json` before `--bundles`. Clear the variable before making a small installer.

The Rust host starts one import at a time and uses a Windows job object to stop the worker and descendants when the window closes or an import times out.

The first import downloads four [base.en files](https://huggingface.co/Systran/faster-whisper-base.en/tree/3d3d5dee26484f91867d81cb899cfcf72b96be6c) and verifies the size and SHA-256 of each. Downloaded files live in `%LOCALAPPDATA%\com.yucben.mora\models\base.en`. A retry reuses valid files. Saved clips in the sibling `clips` directory work offline. Check access to YouTube for video errors and Hugging Face for model errors. For microphone errors, check Windows microphone privacy settings and the WebView2 permission prompt.

To use a separate study library, set `MORA_DATA_DIR` to an absolute directory before launching Mora. It holds `clips`, `models` and the optional coach configuration. Changing this setting leaves the original library in place.

## Windows 10 measurements

We chose PyInstaller in directory mode so the worker can start directly from installed files. It preserves the existing word timing and segmentation code. The installer supplies the runtime, and a new worker exits after each probe or import.

| Test on Windows 10 x64, commit `b3b6774` | Result |
| --- | --- |
| Worker on disk, including FFmpeg and Deno | 480.4 MiB |
| Worker startup (`--help`) | 1.23 s |
| 11 s speech sample with verified local model, first / repeat process | 5.07 s / 2.15 s wall time |
| Transcription within those processes | 3.42 s / 1.59 s |
| Sampled peak worker memory on the first run | 323 MiB |
| Transcript after case and punctuation normalization | 0 errors in this 22-word sample |
| NASA *We Are Going*, first 36 s, model cached | 5.89 s probe, 10.50 s import, 9 segments |

A second test corrupted the model configuration. The worker rejected it offline and retrieved a verified replacement after reconnection. The Windows host tests cover timeout and cleanup when a worker leaves a child holding the output pipe. This small sample checks the packaging and transcription path. For accuracy comparisons, use a larger set of speakers and recording conditions.

## Measure the packaged worker

Run the following commands from the repository root after building. The test uses a temporary cache, fetches a [fixed 11-second speech sample](https://github.com/ggml-org/whisper.cpp/blob/c331e9ca30b539cb5104150cabd654b6d6cd011c/samples/jfk.wav), then repeats with the model cached and HTTP proxies pointed at a closed port. It reports elapsed time, sampled peak worker memory and word errors against 22 reference words.

```powershell
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install psutil
.\.venv\Scripts\python.exe scripts\benchmark_worker.py src-tauri\worker\mora-worker.exe
```
