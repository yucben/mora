import assert from 'node:assert/strict';
import test from 'node:test';
import { formatProgress } from '../ui/progress.js';

test('stage counts are separate and percentages wait for a known total', () => {
  const counts = { total: null, blind_dictation: 1, deep_understanding: 2, extreme_recitation: 0 };
  assert.deepEqual([2, 3, 4].map(stage => formatProgress(counts, stage)), ['1', '2', '0']);
  counts.total = 2;
  assert.deepEqual([2, 3, 4].map(stage => formatProgress(counts, stage)), ['1/2 · 50%', '2/2 · 100%', '0/2 · 0%']);
  assert.equal(formatProgress({ total: 2000, blind_dictation: 1999 }, 2), '1999/2000 · 99%');
});
