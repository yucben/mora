# 0001 — Keep `study-core` Strictly UI-Agnostic and Separate DSP from Audio I/O

All domain state, single-clock loop/spoiler logic, 4-tier speech-aware dictation diffing, WAV/PCM slicing (15 ms raised-cosine edge fades), waveform peak extraction, and pace-normalized fluency analysis live inside a pure, zero-UI-dependency Rust crate (`study-core`). Hardware audio playback and microphone capture sit behind a thin I/O adapter rather than embedding `rodio`/`cpal` directly into the core state machine.

## Considered Options

- **Coupling core logic directly to a GUI framework (`iced`/`egui`/`gpui`) or Tauri commands**: Rejected because Rust desktop UI frameworks still carry severe Windows CJK IME debt (`winit#4843`, `#2780`, `#4508`; `egui#9308`; `gpui#218`), and locking domain logic to one UI makes swapping or headless benchmarking expensive.
- **Owning playback & mic via `rodio` + `cpal` inside the core**: Rejected because `rodio` has unresolved speed-adjusted seek and clock-drift bugs (`rodio#876`, `#638`, `#942`), `kira` lacks mic capture (`kira#93`), and `cpal` on Windows WASAPI lacks duplex streams and risks `RPC_E_CHANGED_MODE` STA/COM failures when co-hosted with Windows UI threads (`cpal#1402`, `#1302`).

## Consequences

- `study-core` compiles and verifies all 4-stage invariants in `< 1 s` with `cargo test` and zero OS/GUI dependencies (verified in `prototypes/study-core-spike`: 6.9 µs diff, 12 µs clickless loop slice, 0.60 ms fluency check, 21.6 MB RSS with two 2-min WAVs loaded).
- When hosted in Tauri 2, Rust pre-slices 15 ms faded PCM buffers and handles pitch-preserved time-stretch, while WebView2's Web Audio API (`AudioBufferSourceNode` + `AudioWorklet`) performs sample-accurate render-thread looping and instant mic loopback cleanly.
