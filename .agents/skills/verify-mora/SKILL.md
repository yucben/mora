---
name: verify-mora
description: Verify Mora's real desktop/web study app (Rust study-host + UI + offline Chromium) after changes to listening stages, dictation, notes, blind spots, coach, dictionary, import/transcription, themes, or storage. Thin wrapper over the repo's 17 Playwright scripts plus Windows WebView2 guidance.
compatibility: Python 3.10+ on Linux/macOS (plus Windows CI for verify_windows.py), Rust release toolchain, uv with Playwright (and numpy for import/transcription journeys), and Chromium.
---

# Verify Mora

Thin cold-start verification wrapper over Mora's existing deterministic harnesses in `scripts/verify_*.py`. Do not duplicate Playwright journeys; run the matching repo scripts through the helper so doctor checks, loopback proxy bypass, Chromium discovery, isolated screenshot capture, and structured proof retention happen consistently.

## Launch

Run from the repository root. Every `scripts/verify_*.py` script starts its own isolated `target/release/study-host` on a random `127.0.0.1` port against a disposable temporary Study Library (synthesizing 16 kHz mono WAV fixtures at runtime) and tears down both the host process and temporary library on exit.

Build the release host binary once whenever Rust code under `crates/` or `Cargo.toml`/`Cargo.lock` changed:

```bash
cargo build --workspace --release --locked
```

No user Study Library or external API key is needed. All Linux browser journeys run offline against loopback stubs.

## Doctor

Run the read-only health check first and whenever anything looks off:

```bash
python3 .agents/skills/verify-mora/scripts/mora_verify.py doctor
```

Doctor checks without mutating the repo:
- Python 3.10+ is active (required by `scripts/ingest_worker.py`).
- `Cargo.toml`, `Cargo.lock`, and an executable `target/release/study-host` exist, and (heuristically, via `target/release/study-host.d` when present) the binary is not older than recorded build inputs and none are missing.
- Core UI assets (`ui/index.html`, `ui/app.js`, `ui/i18n.js`, `ui/theme.js`) and all 17 Linux `scripts/verify_*.py` scripts exist.
- `uv` (or preinstalled Python `playwright`, plus `numpy` for import journeys) and a real Chromium executable (`PLAYWRIGHT_CHROMIUM_PATH`, Playwright cache, or system browser) are available. If Chromium is missing, install it with `uv run --with playwright playwright install --with-deps --only-shell chromium`.

Stop and rebuild/install if doctor exits nonzero.

## Drive

Pick the matching feature group (or single script) from the [feature map](features/README.md), or run `all` for the full 17-script Linux browser suite:

```bash
VERIFY=.agents/skills/verify-mora/scripts/mora_verify.py
PROOF=$(mktemp -d /tmp/mora-verify-proof-XXXXXXXX)
python3 "$VERIFY" run --feature notes-and-blindspots --evidence-dir "$PROOF"
```

Accepted `--feature` targets:
- Feature groups: `study-core-e2e`, `notes-and-blindspots`, `coach-dictionary-context`, `import-and-transcription`, `theme-storage-windows`, or `all`.
- Any single Linux script stem (for example `blindspots`, `e2e`, `transcription`, or `verify_blindspots.py`).

The helper runs `doctor` first, requires a new or empty non-symlink `--evidence-dir` (omitting it creates a unique `/tmp/mora-verify-<target>-*` directory), removes `PYTHONOPTIMIZE` so Python assertions stay active, preserves `NO_PROXY=*` or adds `127.0.0.1,localhost,::1`, sets `VERIFY_SHOT_DIR="$PROOF/shots"`, auto-adds `--with numpy` for `verify_transcription.py` and `verify_import_recovery.py`, and resolves `PLAYWRIGHT_CHROMIUM_PATH` when not already set. Optional flags: `--timeout <sec>` (default `300`) and `--fail-fast`. Do not bypass the real `study-host` HTTP API or weaken assertions.

## Evidence

Inspect `$PROOF/proof-<target>.json`, per-script logs in `$PROOF/logs/`, and any PNG screenshots captured under `$PROOF/shots/` (notably from `verify_e2e.py` and `verify_theme.py`).

Each proof JSON records:
- Exact doctor snapshot and git `HEAD` commit verified.
- Per-script argv, exit code, wall-clock duration, stdout/stderr tail, and log path.
- Complete list of surviving files under `$PROOF` after teardown.

Require `"ok": true`, zero nonzero script exit codes, and visually inspect generated screenshots for UI changes.

## Cleanup

Each `scripts/verify_*.py` script cleans up its own `tempfile.TemporaryDirectory()` and terminates its child `study-host` in a `finally` block. When `mora_verify.py` finishes a script, hits a timeout, or receives `SIGINT`/`SIGTERM`, it checks the entire spawned process group via `os.killpg(pgid, 0)` and terminates all surviving members (`SIGTERM` -> 5s wait -> `SIGKILL`), never using `pkill`.

Cleanup never deletes `$PROOF` and still writes an interrupted `proof-<target>.json` on `SIGINT`/`SIGTERM`. After any run (pass or fail), confirm `$PROOF/proof-<target>.json` and `$PROOF/shots/` still exist and no orphaned `study-host` process from your run remains.

## Helpers

List all groups and mapped scripts:

```bash
python3 .agents/skills/verify-mora/scripts/mora_verify.py list
```

Full sequence example (build if needed -> doctor -> drive one group -> confirm surviving proof):

```bash
VERIFY=.agents/skills/verify-mora/scripts/mora_verify.py
PROOF=$(mktemp -d /tmp/mora-verify-proof-XXXXXXXX)
python3 "$VERIFY" doctor || cargo build --workspace --release --locked
python3 "$VERIFY" doctor
python3 "$VERIFY" run --feature study-core-e2e --evidence-dir "$PROOF"
ls -la "$PROOF"
```
