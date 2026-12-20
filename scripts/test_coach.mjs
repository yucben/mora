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
