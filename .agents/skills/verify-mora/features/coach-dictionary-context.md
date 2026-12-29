# Coach, dictionary & context

## Sub-features

- `verify_coach.py`: Real `study-host` talking to a loopback-only Chat Completions stub while enforcing desktop CSP rules.
- `verify_dictionary.py`: Local offline dictionary lookups against fictional study content.
- `verify_context.py`: Neighboring transcript context resolution across split sentences and distant transcript islands, completely offline.
- `verify_questions.py`: Learner question and translation controls backed by a synthetic local-only coach.
- `verify_question_sources.py`: Combined dictionary and neighboring-speech source attribution with a loopback coach.

## How to get to it (user POV)

Select words or segments inside a clip to inspect offline dictionary entries, expand neighboring context sentences, ask the AI Coach a question, or request translations without leaking external traffic.

## Driving it with mora_verify.py

```bash
PROOF=$(mktemp -d /tmp/mora-verify-coach-XXXXXXXX)
python3 .agents/skills/verify-mora/scripts/mora_verify.py run \
  --feature coach-dictionary-context \
  --evidence-dir "$PROOF"
```

Confirm `"$PROOF/proof-coach-dictionary-context.json"` reports `"ok": true` across all 5 scripts with zero uncaught page errors or unexpected external requests.

## Gotchas

- No real OpenAI/LLM API key is required or used; `verify_coach.py` and `verify_question_sources.py` start an isolated loopback coach HTTP stub, while the other journeys rely on browser route interception or offline fixtures.
- Desktop Cambridge dictionary link tests in Rust (`src-tauri/src/cambridge.rs`) are covered separately by `local_ci.py mora --tier quick` (`cambridge` step).
