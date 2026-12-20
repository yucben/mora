# Study workflow acceptance scenarios

These scenarios describe the target experience. The README describes the current build. Use synthetic material in a temporary library for repeatable tests.

## 1. Resume a session with the right sentence

- Start with two clips and a pre-existing mixed blind spot file. Submit the same omission twice, then correct it. Show feedback for the attempt. The file stays byte-for-byte unchanged and Mora never prompts the learner to save the error.
- Leave a draft with a temporary hint visible. Close and reopen. Recover the source, range, stage, sentence and draft with the answer hidden. Opening a lesson or submitting an attempt leaves completion unchanged until the learner explicitly marks it.
- Save a [study note](adr/0007-learner-controlled-review.md) with sentence audio. Remove the source, restore it, then remove it again and empty Trash. After an offline restart the saved sentence still plays. Clearing temporary files preserves the note and its audio.

## 2. Practice while the rest of an interview is transcribed

- Open a two-hour [source](adr/0008-study-library-and-resume.md), jump to minute 50 and practice a sentence. Let the preceding text arrive, split the original sentence at a new punctuation mark and restart. Verify that the draft and completion mark still belong to the practiced version.
- Reuse the same video through a timestamped link. Mark a sentence complete in minutes 10–15 and open minutes 12–20. The overlap shares the mark and contributes once to the stage total.
- Compare the same loop from a long recording and a short excerpt. Check sample equality including boundary padding, logical bytes read and peak memory. Interrupt a pending range and verify that other material stays usable.

## 3. Explain a complete thought once

- Split “I was running late for another meeting” after “running”. Check that the [coach](adr/0006-segment-coaching.md) uses the following words and that a saved note can play the whole sentence.
- With a fake provider and at least four segments, visit 1, 2 and 1. For fixed context and language, each of the four eligible segments should generate at most once. Reopen completed explanations offline. Inspect outgoing requests for unrelated notes, recordings and dictation drafts.

## 4. Measure the full cost of first use and updates

- From a clean Windows profile, measure the [installer](adr/0009-windows-downloads-and-storage.md), total bytes before first practice, time to first playable sentence and installed size separately. Report media downloads separately from tools and models.
- Interrupt a resource download, retry and update only the UI. Verify that unchanged tools are reused and that an existing clip plays offline while downloads are unavailable.
