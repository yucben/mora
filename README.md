# Mora

[简体中文](README.zh-CN.md)

Practice English with short clips. Listen without seeing the transcript, type what you hear, review missed words and weak forms, then record yourself and compare your timing with the original.

Use the bilingual interface in the Windows desktop app or in a browser with the local Rust server. The import worker transcribes audio on your CPU with Whisper. Once a clip is saved, you can practice offline.

![Mora highlighting weak forms and contractions in a practice sentence](docs/mora-deep.png)

## Windows 10/11 x64 preview

1. Sign in to GitHub to download a test build. Open [Windows desktop builds](https://github.com/yucben/mora/actions/workflows/windows.yml), choose a successful run from the project branch and download **Mora-windows-x64** under **Artifacts**. Extract the ZIP.
2. Double-click the unsigned `Mora_*_x64-setup.exe` installer. Check the build source and the included SHA-256 before running it. Setup installs WebView2 if needed. The installer includes Python, FFmpeg and the transcription runtime.
3. Open **Mora** from Start. No Mora account is required. Choose **+ Import YouTube**, paste a link you have permission to use and select **Probe**. The first import downloads the English speech model from Hugging Face (about 141 MiB). If it fails, reconnect and select **Retry Import**.
4. Open saved clips offline. Grant microphone access when you want to record. Back up `%LOCALAPPDATA%\com.yucben.mora\clips` before uninstalling. The separate `models` folder holds the model cache.

[Build and test the Windows installer](docs/windows.md)

## Run from source on Linux or WSL

Use Linux or WSL with a current stable Rust toolchain, Python 3.10+, and [uv](https://docs.astral.sh/uv/). From the repository root, run

```bash
cargo build --workspace --release --locked
./target/release/study-host
```

1. Open [Mora](http://127.0.0.1:4173) in your browser. The library starts empty.
2. Choose **+ 导入 YouTube** or **+ Import YouTube** and paste a link to a video you have permission to use.
3. Select **Probe**, then **Save to Library**. Mora saves the full audio and transcript. Check **Also save video** to keep a local MP4. A timestamped link to the same video opens the saved material. Restore videos from **Trash** to use them again. The first run downloads worker dependencies and the `base.en` model.
4. Select the clip and press `Ctrl+2` to start dictation. Press `Tab` to replay a segment and `Enter` to check your answer. Use `Ctrl+3` for explanations and `Ctrl+4` for recitation. Allow microphone access when you record.

Start when the first segments appear. Transcription continues in the background. Under **Practice range**, choose a chapter or enter start and end times. To jump to minute 50, enter `50:00` and choose **Continue from start time**. Mora finishes the current batch, then prioritizes the requested passage. Each range keeps its own position and draft.

Check **Segment complete** above the player when you finish a segment. Clear the check to undo it. Blind Dictation, Deep Understanding and Extreme Recitation each have their own marks. Overlapping clips cut from the same source share those marks. Each segment counts once per stage. Include `clips/.mora-progress-v1.json` in your backup.

In **Select** (`Ctrl+1`), search the Study Library by title, channel or source. Star a clip to find it under **Favorites only**. Open **Details** to rename it, or choose **Resume** to return to its last practice stage and sentence.

Mora reopens your last clip, segment and stage with hints hidden and the microphone off. Your position, dictation drafts, favorites and custom titles live in local storage for the current browser or desktop profile and library directory. Clearing site data, changing the site address or moving the library can prevent recovery.

The browser version stores clips, transcripts and study notes under `data/clips/`. The entire `data/` directory is ignored by Git. Set `STUDY_UV_BIN` to choose a specific uv executable or `WHISPER_MODEL_DIR` to use an existing faster-whisper model directory.

If the input meter stays flat while you speak, stop recording and select your microphone in Recite. Press `Alt+R` to try again. Mora remembers your choice and leaves the system default unchanged. If the microphone goes offline, reconnect it or choose another input. Mora skips fluency scoring for silent recordings.

## Dictionary and optional AI coaching

In Deep Understanding, click a word to see its base form, US phonetic transcription and Chinese meanings offline. Choose **Cambridge Dictionary ↗** to open the English–Chinese entry in your browser. The link contains only the lookup word. Choose **Replay segment** to hear the original audio. Select a phrase to replay it when the recording has unambiguous word timings.

Open **Settings → AI coach settings** to choose the teaching language, enter an OpenAI-compatible gateway, model and API key, then enable coaching for this session. Opening Deep Understanding sends the current segment and the next two with nearby text to the gateway. Select English text for translation, grammar or follow-up questions. Questions include the selection, lesson and relevant conversation. Choose **Explain full clip** to request the whole transcript.

In Blind Dictation and Extreme Recitation, **Show translation** reveals the translation for ten seconds. If coaching is on and no translation is available locally, Mora requests a lesson for that sentence. Gateway fees may apply. Disabling coaching or quitting the host clears the key. Saved lessons remain available offline.

## Study Notes

In Deep Understanding (`Ctrl+3`), select an expression in the active segment and press `Ctrl+S`. With no selection, the same shortcut saves the sentence. Choose which translations, explanations and replies to save. Notes from recordings include the source, playback position and sentence audio. Generated examples are text only.

Open **Study Notes** in the top bar to replay the sentence, add a comment or change its review status. Notes stay available offline even after the original clip is gone. Mora keeps note audio in `clips/.study-notes/`. Include this hidden directory in backups. Deleting a note also removes its audio.

Open **Trash** in **Select** to restore a clip. Choosing **Empty Trash** and confirming permanently deletes the clips in Trash. Your Study Notes and their audio stay available. Mora moves older blind spot records to `clips/.legacy-blindspots/<archive>/<id>/blindspots.md`.

Mora clears drafts, saved positions, favorites and custom titles for deleted clips only in the current library and browser or desktop profile. It keeps drafts that changed during deletion and leaves saved drafts in place if it cannot read local storage.

## Storage

Open Settings in the library to see the size of saved content and Trash. The desktop app also lets you clear temporary import files or remove the English speech model after a lookup or import finishes. Removing the model means downloading about 148 MB again on the next transcription. Saved media, progress, notes, note audio and explanations stay available. Emptying Trash requires a separate confirmation. The browser host leaves external model management to its environment.

## Appearance

Mora follows your system theme by default. Click the sun in the top bar to switch to dark mode, or the moon to switch back to light mode. Click the monitor icon to follow the system again. Click it once more to keep the current theme. Mora remembers your choice on this device. Switching themes keeps your audio playing and your dictation draft in place.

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
node --test scripts/test*.mjs
uv run --with playwright playwright install chromium
uv run --with playwright python3 scripts/verify_e2e.py
uv run --with playwright python3 scripts/verify_theme.py
uv run --with playwright python3 scripts/verify_notes.py
uv run --with playwright --with numpy python3 scripts/verify_transcription.py
uv run --with playwright python3 scripts/verify_question_sources.py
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

[Dictionary and phonetic transcription credits](ui/assets/dictionary.txt)
