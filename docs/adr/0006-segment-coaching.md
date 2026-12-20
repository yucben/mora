# 0006 — Keep explanations available offline across coaching providers

Mora will teach meaning, grammar, and pronunciation through the learner's own clips in **Deep Understanding**. Learners will connect their own AI service, including gateways such as Magpie. We will start with online generation and keep the [worker boundary](0002-process-isolated-asr-and-ai-workers.md) open to local models.

## Connecting a coach

All four stages remain available without an AI service. Learners can use the existing offline explanations and read previously saved lessons. When a learner requests a new AI explanation, Mora can offer connection settings.

The first version will use compatible HTTP APIs. A gateway can handle provider selection, keeping the desktop app independent of local Claude Code or Codex installations and their sign-in state.

## Teaching scope

Mora assumes learners already know the basics of English pronunciation. A learner may recognize every word on the page and still miss several in natural speech. The same four stages serve learners at different levels without a placement test or learner profile. The default lesson uses plain Chinese explanations and English examples. Learners can change the teaching language independently of the interface language.

- Show a natural Chinese translation by default in **Deep Understanding**. In **Blind Dictation** and **Extreme Recitation**, reveal the translation only on request for the current segment. Learners can expand phrase correspondences, word senses, literal readings, and relevant cultural context.
- Cover the complete sentence structure. Keep simple clauses brief and explain how the parts of a complex sentence fit together. Use everyday language before introducing grammatical labels. Vary one part of a worked example to show how the meaning changes.
- Pair a word's American English audio and phonetic transcription with playback of the original sentence. Explain weak forms, linking, and stress where they help the learner recognize familiar words.

For example, compare *to* pronounced /tuː/ on its own with a possible weak form /tə/ in *I want to go*. A text-only coach can suggest what to listen for. The learner can replay the clip to hear which pronunciation the speaker used.

Phonetic symbols serve as a quick reference beside a word. Standalone phonetics lessons, sound-by-sound drills, mouth and tongue placement instruction, and pronunciation animations are outside the teaching scope. Individual feedback on a learner's recording remains a separate, later goal. Timing and pauses alone cannot establish which sound a learner produced.

## Looking up words and phrases

Clicking a word opens a short explanation near the word. In “I was running late”, selecting *running* should explain *running late* first. Include the base form *run*, American pronunciation, and phonetic transcription. Further senses, detailed explanations, and follow-up questions open in the side panel.

Bundle a text dictionary so basic lookup works offline without a model. Distinguish dictionary senses from an explanation of the word in this particular sentence. For an isolated word, prefer a licensed recording of an American English speaker and fall back to a system American English voice when available. Keep this reference separate from playback of the original speaker.

Learners can select any span of visible English text in the lesson to translate it, examine the grammar, ask a follow-up question, or save a [study note](0007-learner-controlled-review.md). Offer playback of the selected words when they correspond to a timed passage in the original recording. An example invented by the coach has no original recording.

## Follow-up questions

Learners can choose a common question or type their own in **Deep Understanding**. The coach answers in plain language about the current segment. For example, a learner who asks why *mean* translates as “打算” in *I meant to call you* can get an explanation of *mean to* without copying the sentence.

Give the coach the current text and the context needed to interpret it. Include neighboring speech when a sentence crosses a segment boundary. For a follow-up such as “Can you simplify the second example?”, include the relevant example and the learner's question. Keep unrelated dictation history and personal notes on the device.

## When explanations are generated

Once coaching is enabled, give the current segment priority in **Deep Understanding**. Prepare the next two segments in the background so learners can move ahead with less waiting. Generating an entire clip requires a separate request from the learner.

When a sentence spans segments, use the complete thought to interpret the selection. In “I was running / late for another meeting”, the second part changes the meaning of the first. A newly available neighboring segment can change an explanation even when the selected words stay the same.

Look up an explanation before requesting generation. Share in-flight work for the same passage, context and teaching language. Keep completed explanations on the learner's device for offline reuse across sessions. Reopening the same explanation should require no model call. Looking ahead can incur charges for segments the learner skips, which is why automatic preparation covers only the next two.

## Consequences

An exclusively local coach would require a suitable model on the learner's machine before they could get their first generated explanation. A cloud-only reading experience would make previously studied material depend on connectivity. Local storage separates the choice of coach from access to past explanations.

Learner recordings stay on the device by default. Choosing an online coach for text explanations does not grant permission to upload recordings.
