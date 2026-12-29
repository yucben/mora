# Mora

[简体中文 · 从安装到听写第一句](README.zh-CN.md) · [Windows preview](#install-on-windows) · [Already installed? Start here](#practice-your-first-sentence)

Turn a YouTube interview into English dictation practice. Listen to one sentence at a time, type what you hear and see which words you missed. Then record yourself and compare your timing with the speaker’s.

## Install on Windows

The preview runs on Windows 10 and 11 (x64) and is unsigned. Copy this prompt into an agent that can install apps on your PC.

```text
Install and open the Mora Windows x64 preview. Keep my existing study data.
Go to https://github.com/yucben/mora/actions/workflows/windows.yml
and find the latest successful run on main. Download and unzip Mora-windows-x64.
Verify the installer against the included .sha256 file. Install only if it matches.
Let me handle any GitHub sign-in or Windows security prompts.
```

<details>
<summary>Download and install manually</summary>

1. Sign in to GitHub and open [Windows builds](https://github.com/yucben/mora/actions/workflows/windows.yml?query=branch%3Amain). Choose the latest run with a green check. Scroll to **Artifacts**, download **Mora-windows-x64** and unzip it.
2. [Check the source and SHA-256](docs/windows.md#build), then double-click `Mora_*_x64-setup.exe`. Setup downloads WebView2 if needed. Open **Mora** from the Start menu.

</details>

Mora opens in Chinese. Click **中 / EN** in the top bar to switch to English. You can start without a Mora account. The installer includes the transcription tools. Your first import downloads an English speech model (about 148 MB).

## Practice your first sentence

1. **Import a video.** Pick a short English video you have permission to use, ideally with one clear speaker. Click **+ Import YouTube**, paste the link and click **Probe**. When the title appears, click **Save to Library**.
2. **Listen and type.** As soon as the first sentences are ready, click **Start Blind Dictation**. The first sentence plays with the text hidden. Press `Tab` to replay it. Type what you hear and press `Enter` to grade your answer.
3. **Listen for the missing word.** In the example below, `+for` marks a missed word. Press `Tab` and listen for the quiet *for* between *Thanks* and *meeting*. Add it and press `Enter` to check again.
4. **Mark your progress.** Check **Segment complete** above the player. Press `Alt+Right` to move to the next sentence and `Tab` to play it.

<details>
<summary>Where is Save to Library? See the import screen</summary>

After **Probe** finds the video, look below the title on the right. Mora saves the full audio and transcript. Check **Also save video** to keep an MP4 as well.

![Example import showing Probe beside the link and Save to Library below the video title](docs/mora-import-en.png)

</details>

![Typing “Thanks meeting me at the harbor studio.” scores 88%. Mora highlights the missing “for” between “Thanks” and “meeting”.](docs/mora-dictation-en.png)

## Get more out of each sentence

- **Listen with hints.** In **Blind**, hold `Alt` and tap `H` for more clues. Release `Alt` to hide them. Press `Alt+U` to show or hide the full sentence.
- **Look up a word or save a phrase.** In **Deep** (`Ctrl+3`), click a word for its phonetic transcription and Chinese meanings. Select a phrase and press `Ctrl+S`, or press it with nothing selected to save the whole sentence. Replay it later from **Study Notes** in the top bar.
- **Compare your voice with the speaker’s.** In **Recite** (`Ctrl+4`), press `Alt+R` and allow microphone access. Say the line, then press `Alt+R` again to stop. Press `Alt+M` to hear your recording, then click **Play Native** to hear the original. Listen for pauses and stressed words.

## Pick up where you left off

Go to **Select** (`Ctrl+1`), find the video and click **Resume** to return to your last sentence and stage. Saved material works offline. Blind, Deep and Recite track progress separately.

### Imports and longer videos

Press `Enter` in the link field to probe the video. Check the title and options, then press `Enter` again to save it. After a page reload, Mora tries to find the current library’s import. Choose **Check Import Progress** if the status is unavailable. If the job has stopped, choose **Retry Import**.

Mora retries interrupted downloads automatically. For supported segmented videos, Mora reuses verified parts cached within the last seven days. Changing the video version or download options starts a fresh download. Clearing the temporary cache also removes saved download parts.

Mora transcribes on your CPU while you practice the first sentences. If the initial model download stops, check your connection to Hugging Face and click **Retry Import**. Importing the same video again, even with a timestamp, lets you open the saved copy. If it’s in **Trash**, restore it first.

Under **Practice range**, choose a chapter or enter start and end times. To jump to minute 50, enter `50:00` and choose **Continue from start time**. Mora finishes the current batch, then prioritizes the requested passage. Each range keeps its own position and draft.

### Library and progress

In **Select** (`Ctrl+1`), search the Study Library by title, channel or source. Star a clip to find it under **Favorites only**. Open **Details** to rename it.

Mora reopens your last clip, segment and stage with hints hidden and the microphone off. Your position, dictation drafts, favorites and custom titles live in local storage for the current browser or desktop profile and library directory. Clearing site data, changing the site address or moving the library can prevent recovery.

If two tabs edit the same dictation draft at once, compare both versions before closing the tab. To combine them, copy what you need into the editor and choose **Keep this version**.

Clear **Segment complete** to undo a mark. Overlapping clips cut from the same source share those marks. Each segment counts once per stage. Include `clips/.mora-progress-v1.json` in your backup.

### Recording tips

Press `Alt+C` in **Recite** to loop the sentence with a gap for your turn. Use `Alt+0` through `Alt+3` to go from reading the full text to speaking from memory.

If the input meter stays flat while you speak, stop recording and select your microphone in Recite. Press `Alt+R` to try again. Mora remembers your choice and leaves the system default unchanged. If the microphone goes offline, reconnect it or choose another input. Mora skips fluency scoring for silent recordings.

## Dictionary and optional AI coaching

In **Deep**, click a word to look it up offline. Entries include the base form, US phonetic transcription and Chinese meanings. Choose **Cambridge Dictionary ↗** to open the English–Chinese entry in your browser. The link contains only the lookup word. Choose **Replay segment** to hear the original audio. Select a phrase to replay it when the recording has unambiguous word timings.

Open **Settings → AI coach settings** to choose the teaching language, enter an OpenAI-compatible gateway, model and API key, then enable coaching for this session. Opening **Deep** sends the current segment and the next two with nearby text to the gateway. Select English text for translation, grammar or follow-up questions. Questions include the selection, lesson and relevant conversation. Choose **Explain full clip** to request the whole transcript.

In **Blind** and **Recite**, **Show translation** reveals the translation for ten seconds. If coaching is on and no translation is available locally, Mora requests a lesson for that sentence. Gateway fees may apply. Disabling coaching or quitting the host clears the key. Saved lessons remain available offline.

## Study Notes

In **Deep** (`Ctrl+3`), select an expression in the active segment and press `Ctrl+S`. With no selection, the same shortcut saves the sentence. Choose which translations, explanations and replies to save. Notes from recordings include the source, playback position and sentence audio. Generated examples are text only.

You can also press `Ctrl+S` while writing a comment. If a weak form occurs several times, select the occurrence you want in the sentence. If Mora cannot confirm a save, retry with the same content in the same tab. Saving again after confirmation creates a separate note.

Open **Study Notes** in the top bar to replay the sentence, add a comment or change its review status. Notes stay available offline even after the original clip is gone. Mora keeps note audio in `clips/.study-notes/`. Include this hidden directory in backups. Deleting a note also removes its audio.

## Local data

If imports keep failing, check the local error log at `%LOCALAPPDATA%\com.yucben.mora\import-errors.log` on Windows or `data/clips/import-errors.log` when running from source. The log stores only the time, stage, failure category and HTTP status when available. It uses up to 64 KiB.

Before uninstalling, back up the entire `clips` folder, including hidden files. On Windows it’s in `%LOCALAPPDATA%\com.yucben.mora\clips`, next to the `models` cache. The browser version uses `data/clips/`.

Open **Trash** in **Select** to restore a clip. Choosing **Empty Trash** and confirming permanently deletes the clips in Trash. Your Study Notes and their audio stay available. Mora moves older blind spot records to `clips/.legacy-blindspots/<archive>/<id>/blindspots.md`.

Mora clears drafts, saved positions, favorites and custom titles for deleted clips only in the current library and browser or desktop profile. It keeps drafts that changed during deletion and leaves saved drafts in place if it cannot read local storage.

### Storage

Open Settings in the library to see the size of saved content, temporary files and Trash. Both versions let you clear the download cache after a lookup or import finishes. The desktop app also lets you remove the English speech model. Removing the model means downloading about 148 MB again on the next transcription. Saved media, progress, notes, note audio and explanations stay available. Emptying Trash requires a separate confirmation. The browser host leaves external model management to its environment.

## Appearance

Mora follows your system theme by default. Click the moon in the top bar for dark mode or the sun for light mode. Click the monitor icon to follow the system again. Click it once more to keep the current theme. Mora remembers your choice on this device. Switching themes keeps your audio playing and your dictation draft in place.

Use **Aa** to choose small, default or large text and **中 / EN** to switch languages.

## Keyboard shortcuts

| Action | Shortcut |
| --- | --- |
| Command palette | `Ctrl+K` |
| Switch stage (Select / Blind / Deep / Recite) | `Ctrl+1` / `2` / `3` / `4` |
| Replay the sentence while typing in Blind | `Tab` |
| Play / pause | `Ctrl+Space` |
| Previous / next segment | `Alt+Left` / `Alt+Right` |
| Rewind 1.5s | `Alt+[` |
| Playback speed (pitch-preserved 0.7x to 1.3x) | `Ctrl+-` / `Ctrl+=` |
| Show hints while holding Alt | Hold `Alt` (step via `Alt+H` or `Alt+1..4`) |
| Show or hide the transcript in Blind | `Alt+U` |
| Grade dictation / advance to next segment | `Enter` / `Ctrl+Enter` |
| Choose how much text to show in Recite | `Alt+0` / `1` / `2` / `3` |
| Loop the sentence in Recite | `Alt+C` |
| Record or stop / replay your recording in Recite | `Alt+R` / `Alt+M` |

## Run from source on Linux or WSL

On Linux or WSL, install Git, [stable Rust](https://rustup.rs/), Python 3.10+ and [uv](https://docs.astral.sh/uv/). Then run these commands in a terminal.

```bash
git clone https://github.com/yucben/mora.git
cd mora
cargo build --workspace --release --locked
./target/release/study-host
```

Leave the terminal open and visit [Mora](http://127.0.0.1:4173) in your browser. Click **中 / EN** to switch to English and [practice your first sentence](#practice-your-first-sentence). The first import downloads worker dependencies and the Whisper `base.en` model. Press `Ctrl+C` in the terminal to stop the server.

The entire `data/` directory is ignored by Git. Set `STUDY_UV_BIN` to choose a specific uv executable or `WHISPER_MODEL_DIR` to use an existing faster-whisper model directory.

[Build and test the Windows installer](docs/windows.md)

## Verification

Build the release binary first. The checks also use Node.js and Chromium. On Linux systems missing browser libraries, use `playwright install --with-deps chromium` in the installation step. The browser check uses generated test audio and a simulated YouTube worker. It runs against the real local server in a temporary directory.

```bash
RUSTFLAGS="-D warnings" cargo test --workspace --locked
uv run --with numpy --with yt-dlp==2026.12.12 python3 -m unittest scripts/test_ingest_worker.py scripts/test_download_recovery.py
node --check ui/i18n.js
node --check ui/app.js
node --test scripts/test*.mjs
uv run --with playwright playwright install chromium
uv run --with playwright python3 scripts/verify_e2e.py
uv run --with playwright python3 scripts/verify_keyboard.py
uv run --with playwright python3 scripts/verify_resume.py
uv run --with playwright python3 scripts/verify_dictation.py
uv run --with playwright python3 scripts/verify_theme.py
uv run --with playwright python3 scripts/verify_storage.py
uv run --with playwright python3 scripts/verify_notes.py
uv run --with playwright python3 scripts/verify_note_recovery.py
uv run --with playwright python3 scripts/verify_blindspots.py
uv run --with playwright python3 scripts/verify_ranges.py
uv run --with playwright python3 scripts/verify_context.py
uv run --with playwright python3 scripts/verify_dictionary.py
uv run --with playwright --with numpy python3 scripts/verify_transcription.py
uv run --with playwright --with numpy python3 scripts/verify_import_recovery.py
uv run --with playwright python3 scripts/verify_coach.py
uv run --with playwright python3 scripts/verify_questions.py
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
