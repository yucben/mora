import { getStageTabParts } from './i18n.js';

export const stageNames = { 2: 'BlindDictation', 3: 'DeepUnderstanding', 4: 'ExtremeRecitation' };
const counters = { 2: 'blind_dictation', 3: 'deep_understanding', 4: 'extreme_recitation' };

export function formatProgress(progress, stage) {
  const done = progress[counters[stage]];
  if (!progress.total) return String(done);
  // Reserve 100% for the last check, including on very long transcripts.
  const percent = done === progress.total ? 100 : Math.min(99, Math.round(done * 100 / progress.total));
  return `${done}/${progress.total} · ${percent}%`;
}

export function formatClipProgress(progress) {
  if (!progress) return '';
  return [2, 3, 4].map(stage =>
    `${getStageTabParts(stage).primary} ${formatProgress(progress, stage)}`
  ).join('　');
}
