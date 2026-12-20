import assert from 'node:assert/strict';
import test from 'node:test';
import { selectionWindow } from '../ui/context.js';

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

test('selection uses offsets across highlights and repeated words, ignoring punctuation', () => {
  assert.deepEqual(selectionWindow(context, words, last), { start_ms: 1850, end_ms: 2200 });
  const phrase = { ...last, start: 6, end: 19 };
  assert.deepEqual(selectionWindow(context, words, phrase), { start_ms: 780, end_ms: 1400 });
  // Some transcripts only carry a timing for the selected phrase.
  assert.deepEqual(selectionWindow(context, words.slice(3, 5), phrase), { start_ms: 780, end_ms: 1400 });
  assert.equal(selectionWindow(context, [words[4]], last), null);
});

test('no original audio for examples, ambiguous alignment, stale text or missing timing', () => {
  assert.equal(selectionWindow(context, words, { ...last, example: true }), null);
  assert.equal(selectionWindow(context, words.slice(0, -1), last), null);
  assert.equal(selectionWindow(context, words, { ...last, sentence: 'Changed' }), null);
  assert.equal(selectionWindow(context, undefined, last), null);
  assert.equal(selectionWindow(context, words.toReversed(), last), null);
});
