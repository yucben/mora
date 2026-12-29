# Import & transcription

## Sub-features

- `verify_transcription.py`: Offline two-hour progressive audio import, transcription progress rendering, simulated failure, and clean restart inside a temporary Study Library.
- `verify_import_recovery.py`: Offline import recovery protocol between the release `study-host` and the Python ingest worker across interruptions.

## How to get to it (user POV)

Import a long audio file into Mora, observe progressive segment ingestion while studying early segments, recover gracefully if transcription fails or the app restarts mid-import, and confirm partial progress is preserved.

## Driving it with mora_verify.py

```bash
PROOF=$(mktemp -d /tmp/mora-verify-import-XXXXXXXX)
python3 .agents/skills/verify-mora/scripts/mora_verify.py run \
  --feature import-and-transcription \
  --evidence-dir "$PROOF"
```

Confirm `"$PROOF/proof-import-and-transcription.json"` shows `"ok": true` for both scripts and inspect `logs/verify_transcription.log` and `logs/verify_import_recovery.log`.

## Gotchas

- Both scripts require `numpy` in addition to `playwright`. `mora_verify.py` automatically passes `--with numpy` to `uv run`; if invoking manually, include `--with playwright --with numpy`.
- Worker-only unit tests (`scripts/test_ingest_worker.py` and `scripts/test_download_recovery.py` with `yt-dlp==2026.12.12`) belong to fast CI (`local_ci.py mora --tier quick`), whereas this journey proves full browser + `study-host` + worker integration.
