# 0003 — Adopt Single-Window Tauri 2 Target, Modern Keybindings, and Hybrid Local/BYOK AI

The client targets a single-window minimalist desktop shell (Tauri 2 over `study-core`, previewed locally via `study-host` during initial iteration) with focus-safe modern shortcuts (`Tab`, hold-`Alt`, `Ctrl+K`, `Alt+R`/`Alt+M`), soft-gated four-stage English single-user study flow, and hybrid local Whisper plus optional BYOK cloud AI.

## Considered Options

- **Pure Rust GPU GUIs (`iced`, `egui`, `gpui`)**: Rejected due to live Windows Chinese IME blockers (`winit#4843`, `#2780`, `#4508`; `egui#9308`; `gpui#218`).
- **Terminal TUI (`ratatui` + `crossterm`)**: Rejected as primary shell because `crossterm` drops bare `Alt` modifier events on Windows (`parse.rs`) and caps waveform resolution to braille cells.
- **Vim modal shortcuts**: Rejected in favor of zero-mode focus-safe modifiers so Stage 2 dictation typing never collides with playback controls.

## Consequences

- The desktop app must remain single-window to avoid WebView2 multi-window Chinese IME drift (`tauri#16391`).
- Every UI asset under `ui/` communicates through the same thin JSON plus raw-PCM contract whether served by `study-host` or wrapped in Tauri 2 commands.
