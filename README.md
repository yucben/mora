# Mora

[简体中文](README.zh-CN.md)

Practice English with short clips. Listen without seeing the transcript, type what you hear, review missed words and weak forms, then record yourself and compare your timing with the original.

Mora runs a local Rust server and a browser interface in Chinese and English. The import worker transcribes audio on your CPU with Whisper. Once a clip is saved, you can practice offline.

![Mora highlighting weak forms and contractions in a practice sentence](docs/mora-deep.png)

## Quick start

Use Linux or WSL with a current stable Rust toolchain, Python 3.10+, and [uv](https://docs.astral.sh/uv/). From the repository root, run

```bash
cargo build --workspace --release --locked
./target/release/study-host
```

1. Open [Mora](http://127.0.0.1:4173) in your browser. The library starts empty.
2. Choose **+ 导入 YouTube** or **+ Import YouTube** and paste a link to a video you have permission to use.
3. Select a chapter or set a window of 10 seconds to 6 minutes. Start the import. The first run downloads worker dependencies and the `base.en` model.
4. Select the clip and press `Ctrl+2` to start dictation. Press `Tab` to replay a segment and `Enter` to check your answer. Use `Ctrl+3` for explanations and `Ctrl+4` for recitation. Allow microphone access when you record.

Mora stores clips, transcripts and study notes under `data/clips/`. The entire `data/` directory is ignored by Git. Set `STUDY_UV_BIN` to choose a specific uv executable or `WHISPER_MODEL_DIR` to use an existing faster-whisper model directory.

## Keyboard shortcuts

| Action | Shortcut |
| --- | --- |
| Command palette | `Ctrl+K` |
| Switch stage (Select / Blind / Deep / Recite) | `Ctrl+1` / `2` / `3` / `4` |
| Replay active segment (focus-safe inside input) | `Tab` |
| Play / pause | `Ctrl+Space` |
| Previous / next segment (auto re-hides Spoiler Guard) | `Alt+Left` / `Alt+Right` |
| Rewind 1.5s | `Alt+[` |
| Playback speed (pitch-preserved 0.7x to 1.3x) | `Ctrl+-` / `Ctrl+=` |
| Ephemeral 4-step hint peek (release to hide) | Hold `Alt` (step via `Alt+H` or `Alt+1..4`) |
| Soft-gate unlock current segment text | `Alt+U` |
| Grade dictation / advance to next segment | `Enter` / `Ctrl+Enter` |
| Recall cue level L0 to L3 (Stage 4) | `Alt+0` / `1` / `2` / `3` |
| Toggle Chorusing proportional loop (Stage 4) | `Alt+C` |
| Record / instant self-playback (Stage 4) | `Alt+R` / `Alt+M` |

## Verification

Build the release binary first. The checks also use Node.js and Chromium. On Linux systems missing browser libraries, use `playwright install --with-deps chromium` in the installation step. The browser check uses generated test audio and a simulated YouTube worker. It runs against the real local server in a temporary directory.

```bash
RUSTFLAGS="-D warnings" cargo test --workspace --locked
uv run --with numpy python3 -m unittest scripts/test_ingest_worker.py
node --check ui/i18n.js
node --check ui/app.js
uv run --with playwright playwright install chromium
uv run --with playwright python3 scripts/verify_e2e.py
```

## Project layout

- [study-core](crates/study-core/) handles playback, dictation scoring, hints, fluency analysis and local storage.
- [study-host](crates/study-host/) serves the interface and API and runs one import at a time.
- [ingest_worker.py](scripts/ingest_worker.py) fetches the selected audio, transcribes it and splits it into segments.
- [ui](ui/) contains the bilingual interface.
- The [glossary](GLOSSARY.md) and [architecture decisions](docs/adr/) describe the study workflow and design constraints.

## License

Mora is licensed under the [GNU General Public License, version 3 only](LICENSE) (`GPL-3.0-only`).

Geist and Geist Mono are distributed under the [SIL Open Font License 1.1](ui/fonts/OFL.txt).
