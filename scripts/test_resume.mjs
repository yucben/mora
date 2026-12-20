import assert from 'node:assert/strict';
import test from 'node:test';
import { studySession } from '../ui/resume.js';

const target = { id: 2, original_start_ms: 60000, original_end_ms: 63960, text: 'I was late.' };
const clip = { id: 'demo', source: 'Interview', segments: [target] };

test('drafts and positions follow the same sentence across renumbering only', () => {
  const storage = new Map();
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: {
    getItem: key => storage.get(key) ?? null,
    setItem: (key, value) => storage.set(key, value),
    removeItem: key => storage.delete(key),
  } });
  const session = studySession('library-1');
  session.remember(clip, target, 2);
  session.saveDraft(clip, target, 'I was');
  const resumed = studySession('library-1');
  const earlier = { ...target, original_start_ms: 20000, original_end_ms: 21460 };
  const moved = { ...target, id: 3 };
  const updated = { ...clip, segments: [earlier, moved] };
  assert.equal(resumed.lastClip([updated]), updated);
  assert.equal(resumed.lastClip([]), undefined);
  assert.deepEqual(resumed.position(updated), { index: 1, stage: 2 });
  assert.equal(resumed.draft(updated, moved), 'I was');
  assert.equal(resumed.draft(updated, earlier), '');
  for (const changed of [{ ...target, original_end_ms: 61460 }, { ...target, text: 'I arrived.' }]) {
    assert.equal(resumed.position({ ...clip, segments: [changed] }), null);
    assert.equal(resumed.draft(clip, changed), '');
  }
  assert.equal(studySession('library-2').draft(clip, target), '');
  assert.equal(studySession('library-2').lastClip([clip]), undefined);
  resumed.saveDraft(updated, moved, '');
  assert.equal(studySession('library-1').draft(clip, target), '');
});

test('blocked storage keeps drafts usable in memory and warns once', () => {
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, get() { throw Error('blocked'); } });
  let warnings = 0;
  const session = studySession('library', () => warnings++);
  assert.equal(session.position(clip), null);
  session.remember(clip, target, 3);
  session.saveDraft(clip, target, 'hello');
  assert.equal(session.draft(clip, target), 'hello');
  assert.equal(warnings, 1);
});
