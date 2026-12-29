import assert from 'node:assert/strict';
import test from 'node:test';
import { studySession, parseTimecode, rangeBounds, transcriptionGap } from '../ui/resume.js';

const target = { id: 2, original_start_ms: 60000, original_end_ms: 63960, text: 'I was late.' };
const clip = { id: 'demo', source: 'Interview', segments: [target] };

function resetStorage() {
  mockStorage('localStorage');
  mockStorage('sessionStorage');
}

function mockStorage(area) {
  const storage = new Map();
  Object.defineProperty(globalThis, area, { configurable: true, value: {
    get length() { return storage.size; },
    key: i => [...storage.keys()][i],
    getItem: key => storage.get(key) ?? null,
    setItem: (key, value) => storage.set(key, value),
    removeItem: key => storage.delete(key),
  } });
}

test('a pending draft guards close before pagehide can discover a conflict', async t => {
  resetStorage();
  const held = Promise.withResolvers();
  globalThis.window = new EventTarget();
  t.after(() => { delete globalThis.window; });
  window.navigator = { locks: { request: (_, commit) => held.promise.then(commit) } };
  const guarded = () => !window.dispatchEvent(new Event('beforeunload', { cancelable: true }));
  const first = studySession('library');
  const second = studySession('library');
  const mine = second.openDraft(clip, target);
  const writes = [first.openDraft(clip, target).edit('first'), mine.edit('second')];
  first.flushDrafts(); // First tab's pagehide runs while both lock requests are queued.
  assert.equal(first.draft(clip, target), 'first');
  assert.equal(mine.other, null);
  assert.ok(guarded(), 'second tab must warn before its own pagehide');
  second.flushDrafts();
  assert.equal(mine.other, 'first');
  assert.equal(sessionStorage.getItem(mine.key), 'second');
  held.resolve();
  await Promise.all(writes);
  assert.ok(guarded(), 'late lock callbacks must not drop the conflict');
  mine.resolve(false);
  assert.ok(!guarded());

  const pending = mine.edit('removed');
  const removed = new Set([clip.id]);
  second.forgetClips(removed, second.snapshotClips(removed));
  assert.ok(!guarded());
  await pending;
  assert.equal(first.draft(clip, target), '');
  const clean = second.openDraft(clip, target).edit('saved');
  assert.ok(!guarded(), 'non-conflicting pending write must commit cleanly without blocking reload');
  assert.equal(first.draft(clip, target), 'saved');
  await clean;
  assert.ok(!guarded());

  // A temporary storage failure during unload must keep the queued write and close warning alive.
  const retryGate = Promise.withResolvers();
  window.navigator = { locks: { request: (_, commit) => retryGate.promise.then(commit) } };
  const originalSetItem = localStorage.setItem;
  localStorage.setItem = () => { throw new Error('quota'); };
  const failing = second.openDraft(clip, target).edit('recovered');
  assert.ok(guarded(), 'failed unload flush must still warn before closing');
  localStorage.setItem = originalSetItem;
  retryGate.resolve();
  await failing;
  assert.equal(first.draft(clip, target), 'recovered');
  assert.ok(!guarded());

  // A persistent storage failure through lock completion must also keep the close guard active.
  const failGate = Promise.withResolvers();
  window.navigator = { locks: { request: (_, commit) => failGate.promise.then(commit) } };
  localStorage.setItem = () => { throw new Error('quota'); };
  const persistentEditor = second.openDraft(clip, target);
  const persistentFail = persistentEditor.edit('still-unsaved');
  assert.ok(guarded(), 'first close attempt warns while storage fails');
  failGate.resolve();
  await persistentFail;
  assert.ok(guarded(), 'second close attempt still warns after failed lock commit');
  localStorage.setItem = originalSetItem;
  await persistentEditor.edit('recovered-later');
  assert.equal(first.draft(clip, target), 'recovered-later');
  assert.ok(!guarded());

  // Choosing Keep Mine and immediately reloading must commit cleanly without a stale conflict prompt.
  const tab = studySession('library');
  const conflicted = tab.openDraft(clip, target);
  first.saveDraft(clip, target, 'peer');
  await conflicted.edit('mine');
  assert.equal(conflicted.other, 'peer');
  const resolveGate = Promise.withResolvers();
  window.navigator = { locks: { request: (_, commit) => resolveGate.promise.then(commit) } };
  const keeping = conflicted.resolve(true);
  assert.ok(!guarded(), 'resolving Keep Mine on unload must not prompt once committed');
  assert.equal(first.draft(clip, target), 'mine');
  resolveGate.resolve();
  await keeping;
  assert.ok(!guarded());
});

test('editing before a storage event preserves both drafts and rechecks a stale choice', () => {
  resetStorage();
  const tab = studySession('library');
  const editor = tab.openDraft(clip, target);
  const other = studySession('library');
  editor.edit('start');
  other.saveDraft(clip, target, 'from another tab');
  editor.edit('keep mine');
  assert.equal(editor.other, 'from another tab');
  assert.equal(other.draft(clip, target), 'from another tab');

  const reopened = studySession('library').openDraft(clip, target);
  assert.equal(reopened.text, 'keep mine');
  assert.equal(reopened.other, 'from another tab');
  other.saveDraft(clip, target, '');
  reopened.resolve(true);
  assert.equal(other.draft(clip, target), '');
  assert.equal(reopened.other, '');
  reopened.resolve(true);
  assert.equal(other.draft(clip, target), 'keep mine');
  assert.equal(sessionStorage.length, 0);
});

test('conflicting drafts stay scoped to the library, clip and range through Trash cleanup', () => {
  resetStorage();
  const tab = studySession('library');
  const range = { startMs: 50000, endMs: 65000 };
  const editor = tab.openDraft(clip, target, range);
  studySession('library').saveDraft(clip, target, 'shared', range);
  editor.edit('conflicting');
  assert.equal(studySession('library').openDraft(clip, target).text, '');
  assert.equal(studySession('elsewhere').openDraft(clip, target, range).text, '');
  const removed = new Set([clip.id]);
  tab.forgetClips(removed, tab.snapshotClips(removed));
  assert.equal(studySession('library').openDraft(clip, target, range).text, '');
  assert.equal(sessionStorage.length, 0);
});

test('drafts and positions follow the same sentence across renumbering only', () => {
  resetStorage();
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

test('emptying Trash forgets only deleted clips in the current library', () => {
  resetStorage();
  const kept = { ...clip, id: 'demo-long' };
  const earlier = { ...target, text: 'Earlier wording' };
  const old = studySession('library-1');
  old.saveDraft(clip, earlier, 'old draft');
  const current = studySession('library-1');
  const other = studySession('library-2');
  for (const session of [current, other]) {
    session.remember(kept, target, 3);
    session.saveDraft(kept, target, 'keep me');
    session.remember(clip, target, 2);
    session.saveDraft(clip, target, 'this clip');
  }

  const removed = new Set([clip.id]);
  current.forgetClips(removed, current.snapshotClips(removed));
  for (const session of [current, studySession('library-1')]) {
    assert.equal(session.lastClip([clip]), undefined);
    assert.equal(session.position(clip), null);
    assert.equal(session.draft(clip, target), '');
    assert.equal(session.draft(clip, earlier), '');
    assert.deepEqual(session.position(kept), { index: 0, stage: 3 });
    assert.equal(session.draft(kept, target), 'keep me');
  }
  const reopened = studySession('library-2');
  assert.equal(reopened.lastClip([clip]), clip);
  assert.deepEqual(reopened.position(clip), { index: 0, stage: 2 });
  assert.equal(reopened.draft(clip, target), 'this clip');
});

test('a delayed deletion does not erase another window’s new drafts or resume position', () => {
  resetStorage();
  const failed = { ...clip, id: 'not-deleted' };
  const old = { ...target, text: 'Old wording' };
  const added = { ...target, text: 'New wording' };
  const sender = studySession('library-1');
  sender.remember(clip, target, 2);
  sender.saveDraft(clip, target, 'old draft');
  sender.saveDraft(clip, old, 'obsolete draft');
  sender.saveDraft(failed, target, 'keep this');

  const before = sender.snapshotClips(new Set([clip.id, failed.id]));
  const other = studySession('library-1');
  other.remember(clip, target, 2);
  other.saveDraft(clip, target, 'new draft');
  other.saveDraft(clip, added, 'new sentence');
  sender.forgetClips(new Set([clip.id]), before);

  for (const session of [studySession('library-1'), sender]) {
    assert.equal(session.draft(clip, target), 'new draft');
    assert.equal(session.draft(clip, added), 'new sentence');
    assert.equal(session.draft(clip, old), '');
    assert.equal(session.draft(failed, target), 'keep this');
    assert.equal(session.lastClip([clip]), clip);
    assert.deepEqual(session.position(clip), { index: 0, stage: 2 });
  }
});

test('an unsaved draft cannot hide a newer persisted draft during cleanup', () => {
  resetStorage();
  let warnings = 0;
  const sender = studySession('library', () => warnings++);
  sender.remember(clip, target, 2);
  sender.saveDraft(clip, target, 'old');
  const save = localStorage.setItem;
  localStorage.setItem = (key, value) => {
    if (value.length > 10) throw Error('quota');
    save(key, value);
  };
  sender.saveDraft(clip, target, 'too long for storage');
  assert.equal(warnings, 1);
  const removed = new Set([clip.id]);
  const before = sender.snapshotClips(removed);
  studySession('library').saveDraft(clip, target, 'new');
  sender.forgetClips(removed, before);

  for (const session of [studySession('library'), sender]) {
    assert.equal(session.draft(clip, target), 'new');
    assert.equal(session.lastClip([clip]), clip);
    assert.deepEqual(session.position(clip), { index: 0, stage: 2 });
  }
});

test('an incomplete snapshot cannot authorize removing persistent drafts', () => {
  resetStorage();
  const session = studySession('library');
  session.saveDraft(clip, target, 'keep');
  const read = localStorage.getItem;
  localStorage.getItem = () => { throw Error('unavailable'); };
  const removed = new Set([clip.id]);
  const before = session.snapshotClips(removed);
  localStorage.getItem = read;
  session.forgetClips(removed, before);
  assert.equal(studySession('library').draft(clip, target), 'keep');
});

test('blocked storage keeps drafts usable in memory and warns once', () => {
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, get() { throw Error('blocked'); } });
  let warnings = 0;
  const session = studySession('library', () => warnings++);
  assert.equal(session.position(clip), null);
  session.remember(clip, target, 3);
  session.saveDraft(clip, target, 'hello');
  assert.equal(session.draft(clip, target), 'hello');
  const removed = new Set([clip.id]);
  session.forgetClips(removed, session.snapshotClips(removed));
  assert.equal(session.draft(clip, target), '');
  assert.equal(warnings, 1);
});

test('browsing and renaming preserve practice across reopen, with preferences local to the library', () => {
  resetStorage();
  const first = { ...target, id: 1, original_start_ms: 0 };
  const item = { ...clip, title: 'Original', segments: [first, target] };
  const session = studySession('mine');
  session.remember(item, target, 4);
  const study = session.lastStudy(item.id);
  assert.equal(study.startMs, target.original_start_ms);
  assert.ok(study.at > 0);
  session.remember(item, first, 1);
  session.rename(item, '  New  ');
  session.setFavorite(item.id, true);

  const reopened = studySession('mine');
  assert.equal(reopened.title(item), 'New');
  assert.equal(reopened.isFavorite(item.id), true);
  assert.deepEqual(reopened.position(item), { index: 0, stage: 1 });
  assert.deepEqual(reopened.position(item, true), { index: 1, stage: 4 });
  assert.equal(reopened.position({ ...item, segments: [first] }, true), null);
  assert.deepEqual(reopened.lastStudy(item.id), study);
  const other = studySession('theirs');
  assert.equal(other.title(item), 'Original');
  assert.equal(other.isFavorite(item.id), false);
  assert.equal(other.lastStudy(item.id), null);

  const removed = new Set([item.id]);
  session.forgetClips(removed, session.snapshotClips(removed));
  assert.equal(reopened.title(item), 'Original');
  assert.equal(reopened.isFavorite(item.id), false);
  assert.equal(reopened.lastStudy(item.id), null);
});

test('positions saved before the library added dates still resume the last practice', () => {
  resetStorage();
  const anchor = JSON.stringify([clip.id, clip.source, target.original_start_ms, target.original_end_ms, target.text]);
  localStorage.setItem('mora.study.v1.library.position.demo', JSON.stringify({ stage: 3, anchor }));
  const session = studySession('library');
  session.remember(clip, target, 1);
  assert.deepEqual(session.position(clip, true), { index: 0, stage: 3 });
  assert.equal(session.lastStudy(clip.id).at, undefined);
});

test('preferences changed by a second window during deletion survive cleanup', () => {
  resetStorage();
  const sender = studySession('library');
  const removed = new Set([clip.id]);
  sender.rename(clip, 'Earlier');
  const before = sender.snapshotClips(removed);
  const other = studySession('library');
  other.rename(clip, 'Current');
  other.setFavorite(clip.id, true);
  sender.forgetClips(removed, before);
  assert.equal(sender.title(clip), 'Current');
  assert.equal(sender.isFavorite(clip.id), true);
});

test('unchanged wording in a new revision gets a separate draft and position', () => {
  resetStorage();
  const session = studySession('library-1');
  session.remember(clip, target, 2);
  session.saveDraft(clip, target, 'existing draft');
  const revised = { ...target, revision: 1 };
  assert.equal(session.position({ ...clip, segments: [revised] }), null);
  assert.equal(session.draft(clip, revised), '');
  assert.equal(session.draft(clip, { ...target, revision: 0 }), 'existing draft');
});

test('overlapping ranges keep independent drafts and positions through reopen and Trash cleanup', () => {
  resetStorage();
  const first = { startMs: 50000, endMs: 65000 };
  const next = { startMs: 57000, endMs: 70000 };
  const session = studySession('library');
  session.remember(clip, target, 3);
  session.saveDraft(clip, target, 'continuous');
  session.remember(clip, target, 2, first);
  session.saveDraft(clip, target, 'first', first);
  session.remember(clip, target, 4, next);
  session.saveDraft(clip, target, 'second', next);
  session.remember(clip, target, 1, first);
  const reopened = studySession('library');
  assert.deepEqual(reopened.position(clip, true), { stage: 4, index: 0, range: next });
  assert.deepEqual(reopened.position(clip), { stage: 1, index: 0, range: first });
  assert.deepEqual(reopened.position(clip, true, first), { stage: 2, index: 0, range: first });
  assert.deepEqual(reopened.position(clip, true, null), { stage: 3, index: 0 });
  assert.deepEqual(reopened.ranges(clip.id), [next, first]);
  assert.equal(reopened.draft(clip, target, first), 'first');
  assert.equal(reopened.draft(clip, target, next), 'second');
  assert.equal(reopened.draft(clip, target), 'continuous');
  const removed = new Set([clip.id]);
  session.forgetClips(removed, session.snapshotClips(removed));
  assert.deepEqual(reopened.ranges(clip.id), []);
  assert.equal(reopened.draft(clip, target, first), '');
  assert.equal(reopened.draft(clip, target, next), '');
});

test('timecodes and boundaries use media time, independently of segment IDs', () => {
  assert.equal(parseTimecode('50:00'), 3000000);
  assert.equal(parseTimecode(' 2:00:00.005 '), 7200005);
  assert.equal(parseTimecode('120:00.5'), 7200500);
  for (const invalid of ['50', '50:60', '1:60:00', '-1:20', '', '1:0']) {
    assert.ok(Number.isNaN(parseTimecode(invalid)));
  }
  const segments = [99, 4, 37].map((id, i) => ({
    id, original_start_ms: i * 1000, original_end_ms: i * 1000 + 800,
  }));
  assert.deepEqual(rangeBounds(segments, { startMs: 800, endMs: 2000 }), { first: 1, last: 1 });
  assert.deepEqual(rangeBounds(segments, { startMs: 700, endMs: 2001 }), { first: 0, last: 2 });
});

test('transcription fills a gap in the direction of travel, including silent batches', () => {
  const plan = { batch_ms: 60000, completed: [0, 50] };
  const source = { transcription: plan, transcript_complete: false };
  assert.equal(transcriptionGap(source, 0, 60000), null);
  assert.equal(transcriptionGap(source, 0, 3000000), 60000);
  assert.equal(transcriptionGap(source, 0, 3000000, true), 2940000);
  assert.equal(transcriptionGap(source, 125000, 180000), 125000);
  plan.completed.push(2);
  assert.equal(transcriptionGap(source, 125000, 180001), 180000);
  source.transcript_complete = true;
  assert.equal(transcriptionGap(source, 125000, 180001), null);
});
