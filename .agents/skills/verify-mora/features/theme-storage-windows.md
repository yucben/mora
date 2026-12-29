# Theme, storage & Windows

## Sub-features

- `verify_theme.py`: Theme switching in the real UI against `study-host` with a synthetic clip, verifying persisted visual tokens and screenshots.
- `verify_storage.py`: Temporary library storage inspection and simulated desktop resource indicators in the storage dialog.
- `verify_windows.py` *(Windows CI only)*: Installs the built NSIS installer (`Mora-windows-x64`) and exercises the actual Tauri WebView2 desktop app on a clean Windows runner (`.github/workflows/windows.yml`).

## How to get to it (user POV)

Open Mora settings to switch visual themes and inspect storage/resource status; on Windows desktop, install the NSIS package and launch the native WebView2 window.

## Driving it with mora_verify.py

On Linux/WSL (runs `verify_theme.py` and `verify_storage.py`):

```bash
PROOF=$(mktemp -d /tmp/mora-verify-theme-XXXXXXXX)
python3 .agents/skills/verify-mora/scripts/mora_verify.py run \
  --feature theme-storage-windows \
  --evidence-dir "$PROOF"
```

Confirm `"$PROOF/proof-theme-storage-windows.json"` reports `"ok": true` and inspect any theme screenshots saved under `"$PROOF/shots/"`.

For Windows WebView2 changes (`src-tauri/`, `packaging/worker/`, or NSIS installer):
- `verify_windows.py` cannot execute on Linux/WSL (`verified-unreachable` locally because it requires Windows WebView2 + NSIS).
- Prove it via GitHub Actions `.github/workflows/windows.yml` (`installer` job on `windows-2022`) on the PR, which builds the NSIS installer and runs `python -u scripts/verify_windows.py` on a clean runner.

## Gotchas

- `windows.yml` intentionally pins `windows-2022` because elevated `windows-2025` runners drop WebView2 CDP/synthetic-microphone arguments; do not assume local Linux browser passes cover Windows WebView2 packaging regressions.
- Check `shots/` after `verify_theme.py` if you changed CSS tokens or `ui/theme.js`.
