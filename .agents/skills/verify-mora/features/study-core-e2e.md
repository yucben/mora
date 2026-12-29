# Study core & E2E

## Sub-features

- `verify_e2e.py`: Full 4-stage listening workflow (`zh` and `en` locales, `1024x700` and `1280x800` viewports), zero horizontal overflow, Spoiler Guard zero-leakage, live locale hot-switch, bilingual `Ctrl+K` command palette search, structured Rust Coach & Fluency diagnostics, and visual screenshots.
- `verify_dictation.py`: Inline omission and diff corrections rendered after grading Blind Dictation.
- `verify_keyboard.py`: Keyboard focus retention and shortcut/command execution across stages.
- `verify_ranges.py`: Custom playback range selection and looping behavior.

## How to get to it (user POV)

Open Mora against a Study Library clip, step through Stages 1–4 (`stage-tab-1` through `stage-tab-4`), submit Blind Dictation text, toggle locale (`zh`/`en`), invoke `Ctrl+K` command palette, and select/play custom transcript ranges.

## Driving it with mora_verify.py

```bash
PROOF=$(mktemp -d /tmp/mora-verify-core-XXXXXXXX)
python3 .agents/skills/verify-mora/scripts/mora_verify.py run \
  --feature study-core-e2e \
  --evidence-dir "$PROOF"
```

For a single targeted script (for example inline dictation diff):

```bash
PROOF=$(mktemp -d /tmp/mora-verify-dictation-XXXXXXXX)
python3 .agents/skills/verify-mora/scripts/mora_verify.py run \
  --feature dictation \
  --evidence-dir "$PROOF"
```

Verify `"$PROOF/proof-study-core-e2e.json"` reports `"ok": true` for all 4 scripts and inspect the captured PNG screenshots in `"$PROOF/shots/"`.

## Gotchas

- `verify_e2e.py` is the heaviest script (2,100+ lines) and writes visual review screenshots to `VERIFY_SHOT_DIR` (automatically pointed at `<evidence-dir>/shots`).
- Running against an outdated `target/release/study-host` after editing `crates/` will test stale Rust logic; `mora_verify.py doctor` blocks stale builds.
- If the local machine sets `HTTP_PROXY` without loopback exemptions, `mora_verify.py` adds `127.0.0.1,localhost` to `NO_PROXY`/`no_proxy`; do not strip it when invoking scripts directly.
