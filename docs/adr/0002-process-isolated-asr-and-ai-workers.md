# 0002 — Isolate Local ASR and AI Inference in Killable Background Workers

Heavy speech transcription (local `faster-whisper`) and LLM/AI calls execute outside the main desktop process behind a swappable `Transcriber` / `Coach` worker seam (spawned child process or isolated HTTP worker) rather than loading ML runtimes into the main application process.

## Considered Options

- **Embedding Whisper / CTranslate2 / PyTorch inside the main desktop process**: Rejected because local `faster-whisper base.en int8` spikes RAM to ~500 MB (vs. 21.6 MB for `study-core` alone), `faster-whisper#1762` documents persistent `decode_audio()` RSS leaks in long-running processes, and CPU-heavy inference on a no-GPU laptop would compete with audio scheduling and bloat steady-state idle RAM permanently.

## Consequences

- Steady-state study sessions (listening, dictation, comprehension, recitation) stay strictly within the low-memory budget because the ASR worker exits and returns 100% of its memory to the OS immediately after producing a Clip's word-timestamp JSON.
- Switching between local offline Whisper (`faster-whisper` / `whisper.cpp`) and cloud BYOK APIs requires zero changes to `study-core` or the UI shell.
