# Windows desktop preview

Mora uses a single Tauri 2 window on Windows x64. WebView2 loads the bundled UI from a private HTTPS origin. Requests under `/api/` run through the same Rust router as the browser version. The desktop app listens on no TCP port.

## Build

Use a Windows x64 developer machine with the Visual Studio C++ build tools, Windows SDK, stable Rust MSVC, Python 3.12 x64, Node.js 24 and WebView2. From the repository root in PowerShell, run

```powershell
cargo test --workspace --locked
.\packaging\worker\build.ps1
npx --yes @tauri-apps/cli@2.13.1 build --bundles nsis --ci -- --locked
```

The installer is under `src-tauri/target/release/bundle/nsis/`. The [Windows workflow](../.github/workflows/windows.yml) installs the result under a path with spaces and Chinese characters. On the disposable runner, [the smoke test](../scripts/verify_windows.py) drives WebView2 with a generated clip and virtual microphone, saves a note and checks it after a restart. It uses a temporary debugging port on that runner. Production launches do not set debugging flags.

For a test build, compare the SHA-256 printed by the workflow with the hash of the extracted file.

```powershell
Get-FileHash .\Mora_*_x64-setup.exe -Algorithm SHA256
```

## Import and offline practice

The installer carries a [PyInstaller directory](../packaging/worker/) containing the CPU transcriber, Python runtime, FFmpeg, yt-dlp, EJS and Deno. Keep the worker and its support files together. The Rust host starts one import at a time and uses a Windows job object to stop the worker and descendants when the window closes or an import times out.

The first import downloads four [base.en files](https://huggingface.co/Systran/faster-whisper-base.en/tree/3d3d5dee26484f91867d81cb899cfcf72b96be6c) and verifies the size and SHA-256 of each. Downloaded files live in `%LOCALAPPDATA%\com.yucben.mora\models\base.en`. A retry reuses valid files. Saved clips in the sibling `clips` directory work offline. Check access to YouTube for video errors and Hugging Face for model errors. For microphone errors, check Windows microphone privacy settings and the WebView2 permission prompt.

## Measure the packaged worker

Run the following commands from the repository root after building. The test uses a temporary cache, fetches a [fixed 11-second speech sample](https://github.com/ggml-org/whisper.cpp/blob/c331e9ca30b539cb5104150cabd654b6d6cd011c/samples/jfk.wav), then repeats with the model cached and HTTP proxies pointed at a closed port. It reports elapsed time, sampled peak worker memory and word errors against 22 reference words.

```powershell
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install psutil
.\.venv\Scripts\python.exe scripts\benchmark_worker.py src-tauri\worker\mora-worker.exe
```
