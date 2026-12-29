# Notes & blind spots

## Sub-features

- `verify_notes.py`: Save a highlighted sentence to Study Notes, delete and restore the clip, empty Trash, and replay offline after restarting `study-host`.
- `verify_note_recovery.py`: Independent Study Note actions and recovery across two open browser tabs against the same local host.
- `verify_blindspots.py`: Blind spot annotation persistence, duplicate-phrase overwrite guard (`409` optimistic conflict simulated via API against an active page), `Ctrl+K` palette focus preservation, and deletion syncing `blindspots.md` on disk.
- `verify_resume.py`: Pending clip open handling, user feedback, and two-tab draft recovery against a single local host.

## How to get to it (user POV)

Open a clip, highlight a sentence to save a Study Note, manage clip Trash/restore, switch to Stage 3 (`stage-tab-3`) to add/edit/delete blind spot annotations, and open a second tab to verify concurrent edits never silently overwrite saved data.

## Driving it with mora_verify.py

```bash
PROOF=$(mktemp -d /tmp/mora-verify-notes-XXXXXXXX)
python3 .agents/skills/verify-mora/scripts/mora_verify.py run \
  --feature notes-and-blindspots \
  --evidence-dir "$PROOF"
```

For a single check (for example blind spot conflict protection):

```bash
PROOF=$(mktemp -d /tmp/mora-verify-blindspots-XXXXXXXX)
python3 .agents/skills/verify-mora/scripts/mora_verify.py run \
  --feature blindspots \
  --evidence-dir "$PROOF"
```

Confirm `"$PROOF/proof-notes-and-blindspots.json"` shows `"ok": true` for all 4 scripts and inspect the logs under `"$PROOF/logs/"`.

## Gotchas

- `verify_notes.py` and `verify_blindspots.py` restart `study-host` mid-test to prove real on-disk persistence (`blindspots.md` and note files); a pass proves disk durability, not only in-memory state.
- The three scripts built on `verify_notes.session` (`verify_notes.py`, `verify_note_recovery.py`, `verify_blindspots.py`) abort non-loopback network requests via Playwright route interception, so accidental external font/CDN requests fail immediately.
