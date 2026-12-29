import assert from 'node:assert/strict';
import test from 'node:test';
import { selectionWindow, weakFormSelection } from '../ui/context.js';

const context = { sentence: 'I was running late, very late.', start_ms: 400, end_ms: 2200 };
const words = [
  { text: 'Before', start_ms: 0, end_ms: 390 },
  { text: 'I', start_ms: 400, end_ms: 500 },
  { text: 'was', start_ms: 520, end_ms: 780 },
  { text: 'running', start_ms: 780, end_ms: 1000 },
  { text: 'late', start_ms: 1100, end_ms: 1400 },
  { text: 'very', start_ms: 1500, end_ms: 1800 },
  { text: 'late.', start_ms: 1850, end_ms: 2200 },
];
const last = { start: 25, end: 29, sentence: context.sentence };

test('weak forms keep the original occurrence and never guess at repeated or partial words', () => {
  const sentence = 'Forget it. For me, it’s fine.';
  assert.deepEqual(weakFormSelection(sentence, 'for', 0, 3),
    { text: 'For', sentence, start: 11, end: 14, example: false });
  assert.deepEqual(weakFormSelection(sentence, "it's", 2, 4),
    { text: '’s', sentence, start: 21, end: 23, example: false });
  assert.equal(weakFormSelection(sentence, 'it', 0, 2).start, 7);
  assert.equal(weakFormSelection('For him and for her.', 'for', 0, 3), null);
  assert.equal(weakFormSelection("Don't forget.", 'for', 0, 3), null);
});

test('selection uses offsets across highlights and repeated words, ignoring punctuation', () => {
  assert.deepEqual(selectionWindow(context, words, last), { start_ms: 1850, end_ms: 2200 });
  const phrase = { ...last, start: 6, end: 19 };
  assert.deepEqual(selectionWindow(context, words, phrase), { start_ms: 780, end_ms: 1400 });
  // With only partial timings, "very" disambiguates which "late" was timed.
  assert.deepEqual(selectionWindow(context, words.slice(3, 6), phrase), { start_ms: 780, end_ms: 1400 });
  assert.equal(selectionWindow(context, words.slice(3, 5), phrase), null);
  assert.equal(selectionWindow(context, [words[4]], last), null);
});

test('no original audio for examples, ambiguous alignment, stale text or missing timing', () => {
  assert.equal(selectionWindow(context, words, { ...last, example: true }), null);
  assert.equal(selectionWindow(context, words.slice(0, -1), last), null);
  assert.equal(selectionWindow(context, words, { ...last, sentence: 'Changed' }), null);
  assert.equal(selectionWindow(context, undefined, last), null);
  assert.equal(selectionWindow(context, words.toReversed(), last), null);
});

test('missing middle timings cannot move the first go onto a later go', () => {
  const sentence = 'go home go now';
  const context = { sentence, start_ms: 0, end_ms: 2000 };
  const words = [
    { text: 'go', start_ms: 0, end_ms: 300 },
    { text: 'now', start_ms: 1600, end_ms: 2000 },
  ];
  const select = (start, end) => selectionWindow(context, words, { sentence, start, end });
  assert.equal(select(8, 10), null);
  assert.equal(select(0, 2), null);
  assert.equal(select(8, 14), null);
  assert.deepEqual(select(11, 14), { start_ms: 1600, end_ms: 2000 });
});
