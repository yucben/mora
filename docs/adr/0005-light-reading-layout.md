# 0005 — Light reading layout

Mora uses the light reading layout across clip selection, blind dictation,
deep understanding and recitation. This decision supersedes the palette,
toolbar dimensions and surface rules in [ADR 0004](0004-mora-brand-identity-and-ui-token-constraints.md).
The monochrome mark, local Geist fonts and native CJK fonts remain in place.

## Decision

The earlier interface put 12.5–13 px explanations on a light card inside
a dark workspace. We compared light, dark and split layouts. The light
layout keeps the sentence and both sets of notes in view together on a
desktop, with a single reading surface between the player and the footer.

Use the warm white canvas (`#f8f9f6`) and green controls (`#12634d`).
The stage selector stays in the toolbar. The active clip, segment navigation,
waveform and speed controls stay together. Dictation results retain the four
feedback categories and distinguish errors with different underline patterns.

The default text sizes at the browser's standard 16 px base are 29 px for
the active sentence, 23 px for typed English and 16 px for explanations.
The **Aa** control changes the reading size in place. The browser stores
this preference locally when storage is available.

## Verification

Run `scripts/verify_e2e.py` after building the release binary. The checks
cover the desktop layout, type sizes, draft retention, stage transitions,
hidden transcripts and switching languages. Use the generated screenshots
to inspect line breaks and the space available for notes.
