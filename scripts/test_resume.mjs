import assert from 'node:assert/strict';
import test from 'node:test';
import { studySession } from '../ui/resume.js';

const target = { id: 2, original_start_ms: 60000, original_end_ms: 63960, text: 'I was late.' };
const clip = { id: 'demo', source: 'Interview', segments: [target] };

function resetStorage() {
  const storage = new Map();
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: {
    get length() { return storage.size; },
    key: i => [...storage.keys()][i],
    getItem: key => storage.get(key) ?? null,
    setItem: (key, value) => storage.set(key, value),
    removeItem: key => storage.delete(key),
  } });
}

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
