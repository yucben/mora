import test from 'node:test';
import assert from 'node:assert/strict';
import { createCoach } from '../ui/coach.js';

test('lookahead stops at a missing batch and drops stale picks on navigation', async () => {
  globalThis.document = { getElementById: () => null };
  const segments = [0, 1000, 2000, 3000000].map((start, id) => ({
    id, original_start_ms: start, original_end_ms: start + 900,
  }));
  const report = { coach_enabled: true, lesson_key: 'active', ai_ready: false };
  const state = {
    activeClipId: 'fixture', stage: 3, segmentIdx: 1, coach: { data: report },
    clip: { segments, transcription: { batch_ms: 180000, completed: [0, 16] } },
  };
  const ids = [];
  let resume;
  const gate = new Promise(resolve => { resume = resolve; });
  const controller = createCoach({
    state, currentLesson: () => state.coach.data, update() {},
    async apiJson(path) {
      ids.push(Number(path.split('/').at(-2)));
      if (ids.length === 1) await gate;
      return { lesson_key: ids.length === 1 ? 'active' : 'other', explanations: ['new'] };
    },
  });
  controller.prepare();
  resume();
  await new Promise(setImmediate);
  assert.deepEqual(ids, [1, 2]);
  assert.notEqual(state.coach.data, report);
  assert.equal(report.ai_ready, false);
  ids.length = 0;
  state.coach.data = report;
  state.segmentIdx = 0;
  controller.prepare();
  state.segmentIdx = 3;
  controller.prepare();
  await new Promise(setImmediate);
  assert.deepEqual(ids, [0, 3]);
});

test('a failed stale request leaves the new queue intact and newly available speech can be prepared', async () => {
  globalThis.document = { getElementById: () => null };
  const segments = [0, 3000000, 3240000].map((start, id) => ({
    id, original_start_ms: start, original_end_ms: start + 900,
  }));
  const data = { coach_enabled: true, lesson_key: 'active', ai_ready: false };
  const state = {
    activeClipId: 'fixture', stage: 3, segmentIdx: 0, coach: { data },
    clip: { segments, transcription: { batch_ms: 180000, completed: [0, 16, 18] } },
  };
  const ids = [];
  const controller = createCoach({
    state, currentLesson: () => state.coach.data, update() {},
    async apiJson(path) {
      const id = Number(path.split('/').at(-2));
      ids.push(id);
      if (id === 0) throw new Error('stale');
      return { lesson_key: id === 1 ? 'next' : 'other' };
    },
  });
  controller.prepare();
  state.segmentIdx = 1;
  state.coach.data = { ...data, lesson_key: 'next' };
  controller.prepare();
  await new Promise(setImmediate);
  assert.deepEqual(ids, [0, 1]);
  state.clip.transcript_complete = true;
  controller.prepare(false, true);
  await new Promise(setImmediate);
  assert.deepEqual(ids, [0, 1, 2]);
});

test('a background refresh during an unsuccessful paid call never retries it', async () => {
  globalThis.document = { getElementById: () => null };
  const state = {
    activeClipId: 'fixture', stage: 3, segmentIdx: 0,
    clip: { segments: [{ id: 1, original_start_ms: 0, original_end_ms: 900 }] },
  };
  const data = { coach_enabled: true, lesson_key: 'same', ai_ready: false };
  let calls = 0;
  const controller = createCoach({
    state, currentLesson: () => data,
    async apiJson() { calls++; throw new Error('offline'); },
  });
  controller.prepare();
  controller.prepare(false, true);
  await new Promise(setImmediate);
  controller.prepare(false, true);
  await new Promise(setImmediate);
  assert.equal(calls, 1);
  controller.prepare();
  await new Promise(setImmediate);
  assert.equal(calls, 2);
});

for (const [name, wait, next] of [
  ['failure before lookup finishes still allows the previous sentence', true, 0],
  ['failure after lookup finishes still allows the previous sentence', false, 0],
  ['failure before cache lookup finishes waits for retry', true, 1],
  ['failure after cache lookup finishes waits for retry', false, 1],
  ['failure during an unrelated lookup leaves the new queue intact', true, 2],
]) {
  test('prefetch ' + name, async () => {
    globalThis.document = { getElementById: () => null };
    const segments = [0, 1, 2].map(id => ({
      id, original_start_ms: id * 1000, original_end_ms: id * 1000 + 900,
    }));
    const start = next === 0 ? 1 : 0;
    const data = { coach_enabled: true, lesson_key: String(start), ai_ready: true };
    const state = { activeClipId: 'fixture', stage: 3, segmentIdx: start, clip: { segments }, coach: { data } };
    const ids = [];
    const controller = createCoach({
      state, currentLesson: () => state.coach.data, update() {},
      async apiJson(path) {
        const id = Number(path.split('/').at(-2));
        ids.push(id);
        if (ids.length === 1) throw new Error('timeout');
        return { lesson_key: String(id) };
      },
    });
    controller.prepare();
    state.segmentIdx = next;
    state.coach = { loading: true, data: null };
    if (wait) await new Promise(setImmediate);
    state.coach = { data: { ...data, lesson_key: String(next), ai_ready: false } };
    controller.prepare();
    await new Promise(setImmediate);
    if (next === 0) {
      assert.deepEqual(ids, [2, 0, 1]);
      assert.equal(state.coach.data.ai_ready, true);
      controller.prepare(false, true);
      await new Promise(setImmediate);
      assert.deepEqual(ids, [2, 0, 1]);
      controller.prepare();
      await new Promise(setImmediate);
      assert.deepEqual(ids, [2, 0, 1, 1, 2]);
    } else if (next === 1) {
      assert.deepEqual(ids, [1]);
      controller.prepare();
      await new Promise(setImmediate);
      assert.deepEqual(ids, [1, 1, 2]);
    } else {
      assert.deepEqual(ids, [1, 2]);
    }
    assert.equal(state.coach.data.ai_ready, true);
  });
}
