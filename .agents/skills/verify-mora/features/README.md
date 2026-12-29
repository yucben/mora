# Mora verification feature map

Start with [Launch and Doctor](../SKILL.md#launch) from the repository root. Every journey runs against a freshly built `target/release/study-host` and an isolated disposable Study Library with synthetic offline audio; no user data or external network is touched.

| Feature group | `--feature` | Underlying `scripts/verify_*.py` | Observable user behavior verified |
| --- | --- | --- | --- |
| [Study core & E2E](study-core-e2e.md) | `study-core-e2e` | `verify_e2e`, `verify_dictation`, `verify_keyboard`, `verify_ranges` | 4-stage study flow, spoiler guard, blind dictation inline diff, keyboard focus/palette, range loops, zh/en hot-switch, screenshots. |
| [Notes & blind spots](notes-and-blindspots.md) | `notes-and-blindspots` | `verify_notes`, `verify_note_recovery`, `verify_blindspots`, `verify_resume` | Study notes save/restore/trash, two-tab conflict & recovery, blind spot overwrite protection, pending clip resume. |
| [Coach, dictionary & context](coach-dictionary-context.md) | `coach-dictionary-context` | `verify_coach`, `verify_dictionary`, `verify_context`, `verify_questions`, `verify_question_sources` | Offline dictionary lookup, split-sentence neighboring context, loopback AI coach CSP, question & translation controls. |
| [Import & transcription](import-and-transcription.md) | `import-and-transcription` | `verify_transcription`, `verify_import_recovery` | Two-hour progressive offline import, worker failure & restart recovery (requires `--with numpy`, added automatically). |
| [Theme, storage & Windows](theme-storage-windows.md) | `theme-storage-windows` | `verify_theme`, `verify_storage` (+ Windows CI `verify_windows`) | Theme switching & persistence, storage/desktop resource dialog, plus Windows NSIS + WebView2 CI verification. |

## Driving conventions

- Run the narrowest group matching your change first (for example `notes-and-blindspots`), or run `--feature all` to execute all 17 Linux browser scripts in `.github/workflows/ci.yml` order.
- Pass a single script stem (such as `--feature blindspots`) when iterating on one bug, then run its full group before shipping.
- Rebuild `cargo build --workspace --release --locked` after any Rust change; `doctor` refuses stale release binaries.
- Never bypass `study-host` HTTP routes or weaken script assertions to force a pass.

## Proof rules

- Keep `--evidence-dir` outside the repository (for example `/tmp/mora-verify-proof-<id>`).
- Inspect `proof-<target>.json`, the per-script log files under `logs/`, and screenshots under `shots/` (when running `e2e` or `theme`).
- Require `"ok": true` and verify proof files survive after completion.
