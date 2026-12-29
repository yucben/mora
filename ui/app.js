import { createCoach, showCoachSettings } from './coach.js';
import { showStorage } from './storage.js';
// Mora — Minimalist Geek Single-Window UI
// Vanilla ES2022, zero external dependencies, 100% offline local.

import { lessonSelection, selectionWindow, neighborSource, inSentence } from './context.js';
import { questionPanel } from './questions.js';
import { attachDictionary } from './word-card.js';
import { saveNoteOnce, showStudyNotes } from './notes.js';
import {
  getLocale,
  setLocale,
  toggleLocale,
  getLabelStyle,
  t,
  getStageTabParts,
  getStageShortMode,
  getBlindspotKindOptions,
  translateBlindspotKind,
  translateDiffTier,
  translateClipKind,
  translateImportStage,
  translateImportError,
  translateCoachProvider,
  translateAcceptedNote,
  translateAutoBlindspotNote,
  translateCoachNote,
  translateWeakFormFallback,
  translateCadenceItems,
  translateFluencyFlags,
} from './i18n.js';
import { studySession, parseTimecode, rangeBounds, sameRange, transcriptionGap } from './resume.js';
import { stageNames, formatProgress, formatClipProgress } from './progress.js';

const SPEEDS = [0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.3];
const TARGET_REC_SR = 16000;
// 240 s × 16 kHz × 4 bytes = 15,360,000 bytes, below study-host's 16 MiB limit.
const MAX_REC_SECONDS = 240;
const AUDIO_CACHE_LIMIT = 20;
const YT_CLIP_KINDS = ['podcast', 'interview', 'speech', 'lecture', 'news', 'dialogue'];
const YT_POLL_INTERVAL_MS = 750;
const YT_POLL_RETRY_LIMIT = 5;
const MIC_STORAGE_KEY = 'mora.micInput';

// ============================================================================
// Domain State (Single Source of Truth)
// ============================================================================
const state = {
  clips: [],
  librarySearch: '',
  favoritesOnly: false,
  unreadableClips: [],
  clipLoadState: 'loading', // 'loading' | 'ready' | 'empty' | 'offline'
  activeClipId: null,
  trash: null,
  trashBusy: false,
  selection: null,
  clip: null,
  progress: null,
  progressWrite: null,
  progressDirty: null,
  clipWaveformPeaks: [],
  segmentIdx: 0,
  practiceRange: null,
  rangeEdit: null,
  segmentWaveform: null, // { clipId, segId, peaks, start_ms, end_ms, duration_ms }
  stage: 1,
  speed: 1.0,

  // Stage 1: Clip slicing & preview
  previewSlice: false,
  sliceStartId: null,
  sliceEndId: null,
  sliceTitle: '',
  stage1RevealText: false,

  // Stage 1: YouTube Clip Import
  ytImport: {
    open: false,
    url: '',
    probedUrl: '',
    probing: false,
    probeSeq: 0,
    probe: null,
    keepVideo: false,
    title: '',
    kind: 'podcast',
    submitting: false,
    submitSeq: 0,
    autoSelect: false,
    opening: null,
    error: null, // { key, code? } | null
    job: null, // { job_id, clip_id, status, stage, progress_pct, clip, error }
    pollTimer: null,
    pollErrorCount: 0,
  },

  // Stage 2: Blind Dictation & Zero-Leakage Spoiler Guard
  spoiler: { mode: 'hidden' }, // 'hidden' | { mode: 'peeking', level, text, loading } | { mode: 'unlocked', text }
  altHeld: false,
  peekSeq: 0,
  dictationMode: 'full', // 'full' | 'cloze'
  clozeHint: null, // { key, text }
  session: studySession(null),
  libraryKey: null,
  lastGrade: null, // Only the current attempt, never persisted.
  hintCache: new Map(), // `${clipId}:${segId}:${level}` -> { level, hint_text, word_count }

  // Stage 3: Deep Understanding & Blind Spots
  coach: { key: null, data: null, loading: false, error: null },
  blindspots: [],
  blindspotsMarkdown: '',
  showRawMarkdown: false,
  blindspotFilter: 'segment', // 'segment' | 'clip'

  // Stage 4: Extreme Recitation
  cues: { key: null, data: null, loading: false, error: null },
  cueLevel: 0, // 0..3
  chorusing: {
    enabled: false,
    phase: 'idle', // 'idle' | 'playing' | 'gap'
    gapStartTs: 0,
    gapTotalMs: 0,
    timerId: null,
  },
  micInput: {
    devices: [],
    selected: '',
    missing: false,
    issue: '',
  },
  recording: {
    status: 'idle', // 'idle' | 'starting' | 'recording' | 'analyzing'
    mic: null,
    pcm16k: null,
    buffer: null,
    peaks: [],
    fluency: null,
    playingSelf: false,
    selfStartCtxTime: 0,
    selfDurationSec: 0,
  },

  // Command Palette
  palette: {
    open: false,
    query: '',
    previousFocus: null,
  },

  // Status Telemetry
  statusTimer: null,
  mountedStage: null,
  hoverWaveformRatio: null,
};

// ============================================================================
// DOM References (Static Shell)
// ============================================================================
const dom = {
  app: document.getElementById('app'),
  clipBadge: document.querySelector('[data-testid="active-clip-badge"]'),
  themeControls: document.getElementById('theme-controls'),
  theme: document.getElementById('theme'),
  themeSystem: document.getElementById('theme-system'),
  readingSize: document.getElementById('reading-size'),
  progress: document.getElementById('study-progress'),
  completion: document.getElementById('segment-complete'),
  completionLabel: document.getElementById('completion-label'),
  stageCount: document.getElementById('stage-count'),
  topbarClipTitle: document.getElementById('topbar-clip-title'),
  topbarSegCounter: document.getElementById('topbar-seg-counter'),
  stageRail: document.getElementById('stage-rail'),
  stageTabs: Array.from(document.querySelectorAll('.stage-tab')),
  speedDownBtn: document.getElementById('speed-down-btn'),
  speedPill: document.getElementById('speed-pill'),
  speedUpBtn: document.getElementById('speed-up-btn'),
  localeToggle: document.getElementById('locale-toggle'),
  cmdTrigger: document.getElementById('cmd-palette-trigger'),
  openNotes: document.getElementById('open-notes'),
  settings: document.getElementById('settings-dialog'),
  notesDialog: document.getElementById('notes-dialog'),
  waveformStrip: document.getElementById('waveform-strip'),
  playToggleBtn: document.getElementById('play-toggle-btn'),
  prevSegBtn: document.getElementById('prev-seg-btn'),
  nextSegBtn: document.getElementById('next-seg-btn'),
  waveformWrap: document.getElementById('waveform-canvas-wrap'),
  waveformCanvas: document.getElementById('waveform-canvas'),
  waveformTime: document.getElementById('waveform-time'),
  stageViewport: document.getElementById('stage-viewport'),
  telemetryLeft: document.getElementById('telemetry-left'),
  statusMessage: document.getElementById('status-message'),
  telemetryHints: document.getElementById('telemetry-hints'),
  paletteBackdrop: document.getElementById('palette-backdrop'),
  paletteDialog: document.getElementById('cmd-palette-dialog'),
  paletteInput: document.getElementById('cmd-palette-input'),
  paletteList: document.getElementById('cmd-palette-list'),
};

// ============================================================================
// Utilities & Formatting
// ============================================================================
function enc(v) {
  return encodeURIComponent(String(v));
}

function currentSegment() {
  if (!state.clip || !Array.isArray(state.clip.segments) || state.clip.segments.length === 0) {
    return null;
  }
  const idx = Math.max(0, Math.min(state.segmentIdx, state.clip.segments.length - 1));
  return state.clip.segments[idx] || null;
}

function segKey(clipId = state.activeClipId, seg = currentSegment()) {
  if (!clipId || !seg) return '';
  return `${clipId}:${seg.id}`;
}

function formatMs(ms) {
  const safe = Math.max(0, Number(ms) || 0);
  const totalTenths = Math.floor(safe / 100);
  const tenths = totalTenths % 10;
  const totalSec = Math.floor(totalTenths / 10);
  const secs = totalSec % 60;
  const mins = Math.floor(totalSec / 60);
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}.${tenths}`;
}

function formatSec(sec) {
  return formatMs((Number(sec) || 0) * 1000);
}

function formatDurationShort(ms) {
  const totalSec = Math.round(Math.max(0, Number(ms) || 0) / 1000);
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return `${mins}:${String(secs).padStart(2, '0')}`;
}

function formatSecTimecode(sec) {
  const safe = Math.max(0, Math.round(Number(sec) || 0));
  const hrs = Math.floor(safe / 3600);
  const mins = Math.floor((safe % 3600) / 60);
  const secs = safe % 60;
  if (hrs > 0) {
    return `${hrs}:${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
  }
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
}

function normalizeYoutubeUrl(raw) {
  const trimmed = String(raw ?? '').trim();
  if (!trimmed) {
    return { ok: false, errorKey: 'stage1.ytErrEmptyUrl' };
  }
  const candidate = /^(?:(?:www|m)\.)?(?:youtube\.com|youtu\.be)\//i.test(trimmed)
    ? `https://${trimmed}`
    : trimmed;
  try {
    const parsed = new URL(candidate);
    if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') {
      return { ok: false, errorKey: 'stage1.ytErrInvalidUrl' };
    }
    const host = parsed.hostname.toLowerCase();
    const isYtHost =
      host === 'youtu.be' ||
      host === 'youtube.com' ||
      host === 'www.youtube.com' ||
      host === 'm.youtube.com' ||
      host === 'music.youtube.com';
    if (!isYtHost) {
      return { ok: false, errorKey: 'stage1.ytErrInvalidUrl' };
    }
    if (parsed.protocol === 'http:') {
      parsed.protocol = 'https:';
    }
    return { ok: true, url: parsed.toString() };
  } catch {
    return { ok: false, errorKey: 'stage1.ytErrInvalidUrl' };
  }
}

function el(tag, attrs = {}, children = []) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k === 'className') node.className = v;
    else if (k === 'text') node.textContent = String(v);
    else if (k === 'dataset' && typeof v === 'object') {
      for (const [dk, dv] of Object.entries(v)) {
        if (dv !== undefined && dv !== null) node.dataset[dk] = String(dv);
      }
    } else if (k.startsWith('on') && typeof v === 'function') {
      node.addEventListener(k.slice(2).toLowerCase(), v);
    } else if (k === 'value') {
      node.value = String(v);
    } else if (v === true) {
      node.setAttribute(k, '');
    } else {
      node.setAttribute(k, String(v));
    }
  }
  const items = Array.isArray(children) ? children : [children];
  for (const child of items) {
    if (child === null || child === undefined || child === false) continue;
    if (typeof child === 'string' || typeof child === 'number') {
      node.appendChild(document.createTextNode(String(child)));
    } else {
      node.appendChild(child);
    }
  }
  return node;
}

function setStatus(msg, tone = 'info', durationMs = 3600) {
  if (state.statusTimer) {
    clearTimeout(state.statusTimer);
    state.statusTimer = null;
  }
  dom.statusMessage.textContent = msg || '';
  dom.statusMessage.classList.remove('is-error', 'is-ok');
  if (tone === 'error') dom.statusMessage.classList.add('is-error');
  if (tone === 'ok') dom.statusMessage.classList.add('is-ok');
  if (msg && durationMs > 0) {
    state.statusTimer = setTimeout(() => {
      dom.statusMessage.textContent = '';
      dom.statusMessage.classList.remove('is-error', 'is-ok');
    }, durationMs);
  }
}

// ============================================================================
// HTTP API Boundary (Thin Contract Adapter)
// ============================================================================
async function apiJson(url, options = {}) {
  const headers = { ...(options.headers || {}) };
  if (options.body && typeof options.body === 'string' && !headers['Content-Type']) {
    headers['Content-Type'] = 'application/json';
  }
  const resp = await fetch(url, { ...options, headers });
  if (!resp.ok) {
    if (url.startsWith('/api/import/')) {
      // Read the code before truncation. Never put worker output into a UI error.
      const err = new Error(`HTTP ${resp.status}: import`);
      err.status = resp.status;
      err.importFailure = await resp.json().catch(() => null);
      throw err;
    }
    let detail = '';
    try {
      const text = await resp.text();
      detail = text.slice(0, 180);
    } catch {
      detail = resp.statusText;
    }
    const err = new Error(`HTTP ${resp.status}: ${detail || resp.statusText}`);
    err.status = resp.status;
    throw err;
  }
  return resp.json();
}

async function apiBuffer(url) {
  const resp = await fetch(url);
  if (!resp.ok) {
    throw new Error(`Audio fetch failed (${resp.status})`);
  }
  return resp.arrayBuffer();
}

function libraryBody(payload = {}) {
  if (!state.libraryKey) throw new Error('Library unavailable');
  return JSON.stringify({ ...payload, library_key: state.libraryKey });
}

const api = {
  async listClips() {
    const data = await apiJson('/api/clips');
    useStudyLibrary(data.library_key);
    state.unreadableClips = Array.isArray(data.unreadable) ? data.unreadable : [];
    return data;
  },
  getClip: (id, contextId) =>
    apiJson(`/api/clips/${enc(id)}` + (contextId == null ? '' : '?context_id=' + enc(contextId))),
  setProgress: (id, change) => apiJson(`/api/clips/${enc(id)}/progress`, {
    method: 'PUT', body: JSON.stringify(change),
  }),
  getSegmentWaveform: (clipId, segId, bars = 120) =>
    apiJson(`/api/clips/${enc(clipId)}/segments/${enc(segId)}/waveform?bars=${bars}`),
  getSegmentAudio: (clipId, segId, speed) =>
    apiBuffer(`/api/clips/${enc(clipId)}/segments/${enc(segId)}/audio.wav?speed=${speed.toFixed(1)}`),
  getPassageAudio: (clipId, segId, speed, { start_ms, end_ms }) =>
    apiBuffer(`/api/clips/${enc(clipId)}/segments/${enc(segId)}/passage.wav?start_ms=${start_ms}&end_ms=${end_ms}&speed=${speed.toFixed(1)}`),
  getSegmentHint: (clipId, segId, level) =>
    apiJson(`/api/clips/${enc(clipId)}/segments/${enc(segId)}/hint?level=${level}`),
  gradeSegment: (clipId, segId, hypothesis) =>
    apiJson(`/api/clips/${enc(clipId)}/segments/${enc(segId)}/grade`, {
      method: 'POST',
      body: JSON.stringify({ hypothesis }),
    }),
  getSegmentCues: (clipId, segId) =>
    apiJson(`/api/clips/${enc(clipId)}/segments/${enc(segId)}/cues`),
  getSegmentCoach: (clipId, segId) =>
    apiJson(`/api/clips/${enc(clipId)}/segments/${enc(segId)}/coach`),
  ask: (clipId, segId, payload) =>
    apiJson(`/api/clips/${enc(clipId)}/segments/${enc(segId)}/ask`, {
      method: 'POST', body: JSON.stringify(payload),
    }),
  async listTrash() {
    const items = await apiJson('/api/trash');
    if (items.some(item => !item.library_key || item.library_key !== state.libraryKey)) {
      throw new Error('Trash belongs to a different library');
    }
    return items;
  },
  async emptyTrash(items) {
    // Even a failed batch can report clips already deleted.
    const response = await fetch('/api/trash', {
      method: 'DELETE', headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ items }),
    });
    const { deleted } = await response.json();
    return { ok: response.ok, deleted };
  },
  setTrashed: (id, trashed) => apiJson('/api/trash/' + enc(id), {
    method: trashed ? 'PUT' : 'DELETE', body: libraryBody(),
  }),
  getBlindspots: (clipId) => apiJson(`/api/clips/${enc(clipId)}/blindspots`),
  addBlindspot: (clipId, payload) =>
    apiJson(`/api/clips/${enc(clipId)}/blindspots`, {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  deleteBlindspot: (clipId, bsId) =>
    apiJson(`/api/clips/${enc(clipId)}/blindspots/${enc(bsId)}`, {
      method: 'DELETE',
    }),
  async listNotes() {
    const data = await apiJson('/api/notes');
    const key = data.library_key;
    // Opening the dialog must not reload a lesson with unsaved notes.
    if (typeof key !== 'string' || !key.trim() || (state.libraryKey && key !== state.libraryKey)) {
      throw new Error('Invalid notes library');
    }
    useStudyLibrary(key);
    return data;
  },
  saveNote: (clipId, segId, payload) =>
    apiJson(`/api/clips/${enc(clipId)}/segments/${enc(segId)}/notes`, {
      method: 'POST',
      body: libraryBody(payload),
    }),
  updateNote: (id, payload) =>
    apiJson(`/api/notes/${enc(id)}`, { method: 'POST', body: libraryBody(payload) }),
  deleteNote: (id) => apiJson(`/api/notes/${enc(id)}`, { method: 'DELETE', body: libraryBody() }),
  noteAudio: (id) => apiBuffer(`/api/notes/${enc(id)}/audio.wav`),
  analyzeFluency: (clipId, segId, pcm16k) => {
    const clean =
      pcm16k.byteOffset === 0 && pcm16k.byteLength === pcm16k.buffer.byteLength
        ? pcm16k.buffer
        : pcm16k.slice().buffer;
    return apiJson(`/api/clips/${enc(clipId)}/segments/${enc(segId)}/fluency`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/octet-stream',
        'X-Sample-Rate': String(TARGET_REC_SR),
      },
      body: clean,
    });
  },
  sliceClip: (clipId, payload) =>
    apiJson(`/api/clips/${enc(clipId)}/slice`, {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  probeYoutubeImport: (url) =>
    apiJson('/api/import/probe', {
      method: 'POST',
      body: JSON.stringify({ url }),
    }),
  startYoutubeImport: (payload) =>
    apiJson('/api/import/clip', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  getYoutubeImportJob: (jobId) => apiJson(`/api/import/jobs/${enc(jobId)}`),
};

// ============================================================================
// Web Audio Single-Clock Engine
// ============================================================================
class AudioEngine {
  constructor() {
    this.ctx = null;
    this.cache = new Map();
    this.passage = null;
    this.activeBuffer = null;
    this.activeKey = null;
    this.source = null;
    this.selfSource = null;
    this.isPlaying = false;
    this.playPending = false;
    this.startedAtCtxTime = 0;
    this.startOffsetSec = 0;
    this.pausedOffsetSec = 0;
    this.playSeq = 0;
  }

  ensureContext() {
    if (!this.ctx) {
      const Ctx = window.AudioContext || window.webkitAudioContext;
      this.ctx = new Ctx();
    }
    if (this.ctx.state === 'suspended') {
      this.ctx.resume().catch(() => {});
    }
    return this.ctx;
  }

  cachePut(key, buffer) {
    if (this.cache.has(key)) this.cache.delete(key);
    this.cache.set(key, buffer);
    if (this.cache.size > AUDIO_CACHE_LIMIT) {
      const oldest = this.cache.keys().next().value;
      this.cache.delete(oldest);
    }
  }

  async ensureSegmentLoaded(clipId, segId, speed) {
    const seq = this.playSeq;
    if (state.stage === 3 && state.coach.loading) {
      await state.coach.ready;
      if (seq !== this.playSeq) return null;
    }
    const passage = state.stage === 3 ? this.passage || currentLesson()?.context : null;
    segId = passage?.id ?? segId;
    const key = `${clipId}:${segId}:${speed.toFixed(1)}` +
      (passage ? `:${passage.start_ms}-${passage.end_ms}` : '');
    if (this.activeKey === key && this.activeBuffer) {
      return this.activeBuffer;
    }
    const ctx = this.ensureContext();
    let buffer = this.cache.get(key);
    if (!buffer) {
      const raw = passage
        ? await api.getPassageAudio(clipId, segId, speed, passage)
        : await api.getSegmentAudio(clipId, segId, speed);
      buffer = await ctx.decodeAudioData(raw.slice(0));
      if (seq !== this.playSeq) return null;
      this.cachePut(key, buffer);
    }
    this.activeKey = key;
    this.activeBuffer = buffer;
    this.passagePeaks = passage ? computeRmsPeaks(buffer.getChannelData(0)) : null;
    return buffer;
  }

  stopNative(resetOffset = false) {
    // A play request may still be resuming the context, fetching or decoding.
    this.playSeq++;
    if (this.source) {
      const s = this.source;
      this.source = null;
      s.onended = null;
      try {
        s.stop();
      } catch {
        // already stopped
      }
      try {
        s.disconnect();
      } catch {
        // noop
      }
    }
    if (this.isPlaying) {
      this.pausedOffsetSec = this.getCurrentTime();
    }
    this.isPlaying = false;
    this.playPending = false;
    if (resetOffset) {
      this.passage = null;
      this.passagePeaks = null;
      this.activeKey = null;
      this.activeBuffer = null;
      this.pausedOffsetSec = 0;
      this.startOffsetSec = 0;
    }
    syncTransportUi();
  }

  stopSelf() {
    if (this.selfSource) {
      const s = this.selfSource;
      this.selfSource = null;
      s.onended = null;
      try {
        s.stop();
      } catch {
        // noop
      }
      try {
        s.disconnect();
      } catch {
        // noop
      }
    }
    state.recording.playingSelf = false;
    updateStage4RecControls();
  }

  stopAll(resetOffset = false) {
    this.stopNative(resetOffset);
    this.stopSelf();
  }

  getDuration() {
    if (this.activeBuffer) return this.activeBuffer.duration;
    const passage = state.stage === 3 && (this.passage || currentLesson()?.context);
    if (passage) return (passage.end_ms - passage.start_ms) / 1000 / state.speed;
    const seg = currentSegment();
    if (!seg) return 0;
    const baseMs =
      (seg.padded_end_ms ?? seg.original_end_ms ?? 0) -
      (seg.padded_start_ms ?? seg.original_start_ms ?? 0);
    return Math.max(0, baseMs / 1000 / state.speed);
  }

  getCurrentTime() {
    const dur = this.getDuration();
    if (!this.isPlaying || !this.ctx) {
      return Math.max(0, Math.min(dur, this.pausedOffsetSec));
    }
    const elapsed = this.ctx.currentTime - this.startedAtCtxTime;
    return Math.max(0, Math.min(dur, this.startOffsetSec + elapsed));
  }

  get wantsPlayback() {
    return this.isPlaying || this.playPending;
  }

  async playFrom(offsetSec = 0) {
    const seg = currentSegment();
    if (!state.activeClipId || !seg || isCapturingAudio() || pendingClipOpen()) return;
    // Manual play, seek and rewind all supersede a pending speaking gap.
    if (state.chorusing.enabled) cancelChorusingTimer('playing');
    this.stopSelf();
    this.stopNative(false);
    this.pausedOffsetSec = offsetSec;
    this.playPending = true;
    syncTransportUi();
    const seq = this.playSeq;
    const ctx = this.ensureContext();
    if (ctx.state === 'suspended') {
      await ctx.resume().catch(() => {});
    }
    if (seq !== this.playSeq) return;
    let buffer;
    try {
      buffer = await this.ensureSegmentLoaded(state.activeClipId, seg.id, state.speed);
    } catch (err) {
      if (seq !== this.playSeq) return;
      setStatus(t('status.audioError', { error: err.message }), 'error');
      return;
    } finally {
      if (seq === this.playSeq) {
        this.playPending = false;
        syncTransportUi();
      }
    }
    if (seq !== this.playSeq || !buffer || pendingClipOpen() || dom.notesDialog.open || dom.settings.open) return;

    const clamped = Math.max(0, Math.min(Math.max(0, buffer.duration - 0.02), offsetSec));
    const src = ctx.createBufferSource();
    src.buffer = buffer;
    src.connect(ctx.destination);

    this.source = src;
    this.startOffsetSec = clamped;
    this.pausedOffsetSec = clamped;
    this.startedAtCtxTime = ctx.currentTime;
    this.isPlaying = true;

    src.onended = () => {
      if (this.source !== src) return;
      this.source = null;
      this.isPlaying = false;
      this.pausedOffsetSec = buffer.duration;
      syncTransportUi();
      onChorusingAudioEnd();
    };

    src.start(0, clamped);
    syncTransportUi();
  }

  async togglePlayPause() {
    if (this.wantsPlayback) {
      cancelChorusingTimer();
      this.stopNative();
      return;
    }
    const dur = this.getDuration();
    const resumeAt = this.pausedOffsetSec >= dur - 0.06 ? 0 : this.pausedOffsetSec;
    await this.playFrom(resumeAt);
  }

  async replay(passage = null) {
    if (pendingClipOpen()) return;
    this.passage = passage;
    await this.playFrom(0);
  }

  async rewind(deltaSec = 1.5) {
    const next = Math.max(0, this.getCurrentTime() - deltaSec);
    await this.playFrom(next);
  }

  async seekRatio(ratio) {
    const clampedRatio = Math.max(0, Math.min(1, ratio));
    const dur = this.getDuration();
    await this.playFrom(clampedRatio * dur);
  }

  async playSelf(buffer) {
    if (!buffer || pendingClipOpen()) return;
    cancelChorusingTimer();
    this.stopNative(false);
    this.stopSelf();
    const seq = this.playSeq;
    const ctx = this.ensureContext();
    if (ctx.state === 'suspended') {
      await ctx.resume().catch(() => {});
    }
    if (seq !== this.playSeq || state.stage !== 4 || buffer !== state.recording.buffer) return;
    const src = ctx.createBufferSource();
    src.buffer = buffer;
    src.connect(ctx.destination);
    this.selfSource = src;
    state.recording.playingSelf = true;
    state.recording.selfStartCtxTime = ctx.currentTime;
    state.recording.selfDurationSec = buffer.duration;
    src.onended = () => {
      if (this.selfSource !== src) return;
      this.selfSource = null;
      state.recording.playingSelf = false;
      updateStage4RecControls();
    };
    src.start(0);
    updateStage4RecControls();
  }
}

const audio = new AudioEngine();

// ============================================================================
// Microphone Recorder + Clean 16kHz Mono Resampler
// ============================================================================
class MicRecorder {
  // The audio engine has one context. Share module registration, never capture nodes.
  static workletModule = null;

  constructor(onLimit, onEnded) {
    this.onLimit = onLimit;
    this.onEnded = onEnded;
    this.level = 0;
    this.nextLevelUpdate = 0;
    this.stream = null;
    this.sourceNode = null;
    this.captureNode = null;
    this.sinkGain = null;
    this.chunks = [];
    this.sampleRate = 48000;
    this.active = false;
  }

  async start(deviceId) {
    if (!navigator.mediaDevices || typeof navigator.mediaDevices.getUserMedia !== 'function') {
      throw new Error(t('status.micApiUnavailable'));
    }
    this.active = true;
    const audioConstraints = {
      echoCancellation: false,
      noiseSuppression: false,
      autoGainControl: false,
    };
    if (deviceId) audioConstraints.deviceId = { exact: deviceId };
    this.stream = await navigator.mediaDevices.getUserMedia({
      audio: audioConstraints,
    });
    // Permission can settle after release(), even after returning to the same sentence.
    if (!this.active) return this.release();

    const [track] = this.stream.getAudioTracks();
    const actual = track.getSettings().deviceId;
    if (deviceId && deviceId !== actual) {
      return this.onEnded();
    }
    this.track = track;
    track.addEventListener('ended', this.onEnded);
    if (track.readyState === 'ended') return this.onEnded();
    const ctx = audio.ensureContext();
    if (ctx.state === 'suspended') {
      await ctx.resume();
      if (!this.active) return;
    }

    this.sampleRate = ctx.sampleRate || 48000;
    this.remainingSamples = Math.floor(this.sampleRate * MAX_REC_SECONDS);
    this.sourceNode = ctx.createMediaStreamSource(this.stream);
    this.sinkGain = ctx.createGain();
    this.sinkGain.gain.value = 0;

    if (ctx.audioWorklet && typeof AudioWorkletNode !== 'undefined') {
      try {
        if (!MicRecorder.workletModule) {
          const code = `
            class PcmCaptureProcessor extends AudioWorkletProcessor {
              process(inputs) {
                const input = inputs[0];
                if (input && input[0] && input[0].length > 0) {
                  this.port.postMessage(input[0].slice(0));
                }
                return true;
              }
            }
            registerProcessor('pcm-capture-processor', PcmCaptureProcessor);
          `;
          const blob = new Blob([code], { type: 'application/javascript' });
          const url = URL.createObjectURL(blob);
          MicRecorder.workletModule = ctx.audioWorklet.addModule(url)
            .catch((err) => {
              MicRecorder.workletModule = null;
              throw err;
            })
            .finally(() => URL.revokeObjectURL(url));
        }
        await MicRecorder.workletModule;
        if (!this.active) return;
        const node = new AudioWorkletNode(ctx, 'pcm-capture-processor');
        node.port.onmessage = (ev) => {
          if (ev.data instanceof Float32Array) this.appendSamples(ev.data);
        };
        this.captureNode = node;
      } catch {
        // Fall back only for a request that still owns the microphone.
        if (!this.active) return;
      }
    }

    if (!this.captureNode) {
      const sp = ctx.createScriptProcessor(2048, 1, 1);
      sp.onaudioprocess = (ev) => {
        this.appendSamples(ev.inputBuffer.getChannelData(0).slice());
      };
      this.captureNode = sp;
    }
    this.sourceNode.connect(this.captureNode);
    this.captureNode.connect(this.sinkGain);
    this.sinkGain.connect(ctx.destination);
  }

  appendSamples(samples) {
    if (!this.active || !this.remainingSamples || !samples.length) return;
    const chunk = samples.length > this.remainingSamples ? samples.slice(0, this.remainingSamples) : samples;
    this.chunks.push(chunk);
    const now = performance.now();
    const decay = Math.exp(-chunk.length / (0.13 * this.sampleRate));
    this.level = Math.max(this.level * decay, Math.min(1, Math.sqrt(inputRms(chunk))));
    if (now >= this.nextLevelUpdate) {
      this.nextLevelUpdate = now + 50;
      updateMicInput();
    }
    this.remainingSamples -= chunk.length;
    if (this.remainingSamples === 0) this.onLimit();
  }

  release() {
    this.active = false;
    this.track?.removeEventListener('ended', this.onEnded);
    this.track = null;
    try {
      if (this.sourceNode) this.sourceNode.disconnect();
    } catch {
      // noop
    }
    try {
      if (this.captureNode) {
        if (this.captureNode.port) this.captureNode.port.onmessage = null;
        if ('onaudioprocess' in this.captureNode) this.captureNode.onaudioprocess = null;
        this.captureNode.disconnect();
      }
    } catch {
      // noop
    }
    try {
      if (this.sinkGain) this.sinkGain.disconnect();
    } catch {
      // noop
    }
    // Always stop all media tracks immediately (tauri#6623 lesson)
    if (this.stream) {
      for (const track of this.stream.getTracks()) {
        try {
          track.stop();
        } catch {
          // noop
        }
      }
    }
    this.sourceNode = null;
    this.captureNode = null;
    this.sinkGain = null;
    this.stream = null;

    this.chunks = [];
  }

  stop() {
    const chunks = this.chunks;
    this.release();
    const merged = concatFloat32(chunks);
    return resampleTo16k(merged, this.sampleRate);
  }
}

function inputRms(samples) {
  let sum = 0;
  let sumSq = 0;
  for (const sample of samples) {
    sum += sample;
    sumSq += sample * sample;
  }
  const mean = sum / samples.length;
  return Math.sqrt(Math.max(0, sumSq / samples.length - mean * mean));
}

function isPcmSilent(samples) {
  const frame = TARGET_REC_SR * 0.005;
  const minRms = 1e-4 / 0.16; // Same floor as internal_pauses in study-core.
  let consecutive = 0;
  let activeFrames = 0;
  for (let start = 0; start + frame <= samples.length; start += frame) {
    if (inputRms(samples.subarray(start, start + frame)) < minRms) {
      consecutive = 0;
      continue;
    }
    consecutive++;
    if (consecutive < 3) continue;
    activeFrames += consecutive === 3 ? 3 : 1;
    if (activeFrames >= 8) return false;
  }
  return true;
}

let micRefresh;

function isCapturingAudio() {
  const { status } = state.recording;
  return status === 'starting' || status === 'recording';
}

function micInputState() {
  const { mic } = state.recording;
  return { ...state.micInput, activeLabel: mic?.track?.label || '', level: mic?.level || 0 };
}

function selectMicInput(id) {
  const input = state.micInput;
  if (input.selected === id) return;
  if (isCapturingAudio()) cancelRecording();
  input.selected = id;
  input.missing = false;
  input.issue = '';
  try {
    if (id) localStorage.setItem(MIC_STORAGE_KEY, id);
    else localStorage.removeItem(MIC_STORAGE_KEY);
  } catch {
    // localStorage can throw SecurityError when persistence is disabled.
  }
  updateMicInput();
}

function refreshMicInputs() {
  if (state.stage !== 4 || !navigator.mediaDevices?.enumerateDevices) return;
  const pending = navigator.mediaDevices.enumerateDevices().then(
    (devices) => {
      if (pending !== micRefresh) return micRefresh;
      if (state.stage === 4) applyMicInputs(devices);
    },
    () => pending !== micRefresh ? micRefresh : undefined
  );
  micRefresh = pending;
  return pending;
}

function applyMicInputs(devices) {
  const input = state.micInput;
  const audioInputs = devices.filter((device) => device.kind === 'audioinput');
  input.devices = audioInputs
    .filter(({ deviceId, label }) => deviceId && label && deviceId !== 'default' && deviceId !== 'communications')
    .map(({ deviceId, label }) => ({ id: deviceId, label }));
  // Before permission, browsers can return a single anonymous input.
  const wasMissing = input.missing;
  const identified = !audioInputs.length || audioInputs.some(({ label }) => label);
  input.missing = Boolean(input.selected && identified && !input.devices.some(({ id }) => id === input.selected));
  if (input.missing || wasMissing) input.issue = '';
  else if (identified && input.issue === 'offline') input.issue = 'ended';
  if (state.recording.mic && (input.missing || !audioInputs.length)) {
    if (!input.selected) input.issue = 'ended';
    cancelRecording();
  }
  updateMicInput();
}

function initMicInput() {
  try {
    state.micInput.selected = localStorage.getItem(MIC_STORAGE_KEY) || '';
  } catch {
    state.micInput.selected = '';
  }
  navigator.mediaDevices?.addEventListener('devicechange', refreshMicInputs);
}

function concatFloat32(chunks) {
  let total = 0;
  for (const c of chunks) total += c.length;
  const out = new Float32Array(total);
  let offset = 0;
  for (const c of chunks) {
    out.set(c, offset);
    offset += c.length;
  }
  return out;
}

function resampleTo16k(samples, srcRate) {
  if (!samples || samples.length === 0) return new Float32Array(0);
  if (Math.abs(srcRate - TARGET_REC_SR) < 1) return samples;
  const ratio = srcRate / TARGET_REC_SR;
  const outLen = Math.max(1, Math.floor(samples.length / ratio));
  const out = new Float32Array(outLen);
  if (ratio > 1) {
    const winHalf = Math.max(1, Math.floor(ratio / 2));
    for (let i = 0; i < outLen; i++) {
      const center = i * ratio;
      const start = Math.max(0, Math.floor(center - winHalf));
      const end = Math.min(samples.length, Math.ceil(center + winHalf));
      let sum = 0;
      const count = Math.max(1, end - start);
      for (let j = start; j < end; j++) sum += samples[j];
      out[i] = sum / count;
    }
  } else {
    for (let i = 0; i < outLen; i++) {
      const pos = i * ratio;
      const idx = Math.floor(pos);
      const frac = pos - idx;
      const a = samples[idx] || 0;
      const b = samples[Math.min(samples.length - 1, idx + 1)] || a;
      out[i] = a + (b - a) * frac;
    }
  }
  return out;
}

function computeRmsPeaks(samples, bars = 120) {
  if (!samples || samples.length === 0 || bars <= 0) return [];
  const step = Math.max(1, Math.floor(samples.length / bars));
  const raw = new Array(bars).fill(0);
  let peakMax = 1e-6;
  for (let b = 0; b < bars; b++) {
    const start = b * step;
    const end = Math.min(samples.length, start + step);
    if (start >= samples.length) break;
    let sumSq = 0;
    for (let i = start; i < end; i++) {
      sumSq += samples[i] * samples[i];
    }
    const rms = Math.sqrt(sumSq / Math.max(1, end - start));
    raw[b] = rms;
    if (rms > peakMax) peakMax = rms;
  }
  return raw.map((v) => Math.max(0, Math.min(1, v / peakMax)));
}

// ============================================================================
// High-DPI Canvas Waveform Renderer
// ============================================================================
// The frame loop also paints paused tracks. Only read CSS when the palette changes.
let waveColors;
function refreshWaveColors() {
  const style = getComputedStyle(document.documentElement);
  const names = [
    'baseline', 'slice', 'edge', 'played', 'unplayed', 'hover', 'halo', 'cursor',
    'pass', 'retry', 'neutral', 'track',
  ];
  waveColors = Object.fromEntries(names.map(name => [name, style.getPropertyValue(`--wave-${name}`).trim()]));
}

// Stage 4 recreates its canvases on entry. Cache each size between resizes
// so animation frames don't force layout after updating the time label.
const waveformSizes = new WeakMap();
const waveformResizeObserver = new ResizeObserver((entries) => {
  for (const { target, contentRect } of entries) {
    waveformSizes.set(target, contentRect);
  }
});

function drawWaveformCanvas(canvas, peaks, options = {}) {
  if (!canvas) return;
  let rect = waveformSizes.get(canvas);
  if (!rect) {
    rect = canvas.getBoundingClientRect();
    waveformSizes.set(canvas, rect);
    waveformResizeObserver.observe(canvas);
  }
  const cssW = Math.max(1, Math.floor(rect.width));
  const cssH = Math.max(1, Math.floor(rect.height));
  const dpr = Math.min(window.devicePixelRatio || 1, 3);
  const targetW = Math.floor(cssW * dpr);
  const targetH = Math.floor(cssH * dpr);
  if (canvas.width !== targetW || canvas.height !== targetH) {
    canvas.width = targetW;
    canvas.height = targetH;
  }

  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, cssW, cssH);

  const midY = cssH / 2;
  // Subtle baseline
  ctx.fillStyle = waveColors.baseline;
  ctx.fillRect(0, Math.floor(midY), cssW, 1);

  if (!peaks || peaks.length === 0) return;

  // Optional Stage 1 slice highlight band
  if (options.sliceBand && options.sliceBand.end > options.sliceBand.start) {
    const sx = options.sliceBand.start * cssW;
    const ex = options.sliceBand.end * cssW;
    ctx.fillStyle = waveColors.slice;
    ctx.fillRect(sx, 0, Math.max(2, ex - sx), cssH);
    ctx.fillStyle = waveColors.edge;
    ctx.fillRect(Math.floor(sx), 0, 1, cssH);
    ctx.fillRect(Math.floor(ex), 0, 1, cssH);
  }

  const progress = Math.max(0, Math.min(1, options.progress ?? 0));
  const playedColor = options.playedColor || waveColors.played;
  const unplayedColor = options.unplayedColor || waveColors.unplayed;
  const hoverRatio = options.hoverRatio;

  const count = peaks.length;
  const stride = cssW / count;
  const barW = Math.max(1, Math.min(3, stride * 0.62));
  const maxBarH = Math.max(4, cssH - 8);

  for (let i = 0; i < count; i++) {
    const ratio = (i + 0.5) / count;
    const amp = Math.max(0, Math.min(1, Number(peaks[i]) || 0));
    const barH = Math.max(2, Math.pow(amp, 0.85) * maxBarH);
    const x = Math.floor(i * stride + (stride - barW) / 2);
    const y = Math.round(midY - barH / 2);

    if (options.uniformColor) {
      ctx.fillStyle = options.uniformColor;
    } else if (ratio <= progress) {
      ctx.fillStyle = playedColor;
    } else if (hoverRatio !== null && hoverRatio !== undefined && ratio <= hoverRatio && ratio > progress) {
      ctx.fillStyle = waveColors.hover;
    } else {
      ctx.fillStyle = unplayedColor;
    }
    ctx.fillRect(x, y, barW, barH);
  }

  // Keep the playhead distinct even where it crosses a dark peak.
  if (options.showPlayhead !== false) {
    const px = Math.max(1, Math.min(cssW - 1, Math.round(progress * cssW)));
    ctx.fillStyle = waveColors.halo;
    ctx.fillRect(px - 2, 1, 4, cssH - 2);
    ctx.fillStyle = waveColors.cursor;
    ctx.fillRect(px - 1, 2, 2, cssH - 4);
  }
}

function getMainWaveformPeaks() {
  if (state.stage === 3 && audio.passagePeaks) return audio.passagePeaks;
  if (state.stage === 1) {
    return state.clipWaveformPeaks;
  }
  const seg = currentSegment();
  if (state.segmentWaveform && seg && state.segmentWaveform.segId === seg.id && state.segmentWaveform.peaks.length) {
    return state.segmentWaveform.peaks;
  }
  // Fallback slice of clip peaks so waveform never flashes blank while segment peaks load
  if (seg && state.clip && state.clip.duration_ms > 0 && state.clipWaveformPeaks.length > 0) {
    const total = state.clipWaveformPeaks.length;
    const startIdx = Math.floor(((seg.padded_start_ms ?? seg.original_start_ms) / state.clip.duration_ms) * total);
    const endIdx = Math.max(
      startIdx + 1,
      Math.ceil(((seg.padded_end_ms ?? seg.original_end_ms) / state.clip.duration_ms) * total)
    );
    return state.clipWaveformPeaks.slice(Math.max(0, startIdx), Math.min(total, endIdx));
  }
  return state.clipWaveformPeaks;
}

function computeStage1SliceBand() {
  if (state.stage !== 1 || !state.clip || !state.clip.duration_ms) return null;
  if (state.practiceRange && !state.previewSlice) {
    const { startMs, endMs } = state.practiceRange;
    return { start: startMs / state.clip.duration_ms, end: endMs / state.clip.duration_ms };
  }
  const segs = state.clip.segments || [];
  const startSeg = segs.find((s) => s.id === state.sliceStartId);
  const endSeg = segs.find((s) => s.id === state.sliceEndId);
  if (!startSeg || !endSeg || startSeg.original_start_ms > endSeg.original_start_ms) return null;
  return {
    start: Math.max(0, Math.min(1, startSeg.original_start_ms / state.clip.duration_ms)),
    end: Math.max(0, Math.min(1, endSeg.original_end_ms / state.clip.duration_ms)),
  };
}

function renderFrameLoop() {
  const seg = currentSegment();
  const dur = audio.getDuration();
  const cur = audio.getCurrentTime();

  let progress = 0;
  if (state.stage === 1 && state.clip && state.clip.duration_ms > 0) {
    if (seg) {
      const segStart = (seg.padded_start_ms ?? seg.original_start_ms ?? 0) / 1000;
      progress = Math.max(0, Math.min(1, (segStart + cur * state.speed) / (state.clip.duration_ms / 1000)));
    }
    dom.waveformTime.textContent = `${formatMs(seg ? seg.original_start_ms : 0)} / ${formatMs(state.clip.duration_ms)}`;
  } else {
    progress = dur > 0 ? Math.max(0, Math.min(1, cur / dur)) : 0;
    dom.waveformTime.textContent = `${formatSec(cur)} / ${formatSec(dur)}`;
  }

  drawWaveformCanvas(dom.waveformCanvas, getMainWaveformPeaks(), {
    progress,
    hoverRatio: state.hoverWaveformRatio,
    sliceBand: computeStage1SliceBand(),
    showPlayhead: true,
  });

  // Stage 4 dual envelopes & chorusing live countdown
  if (state.stage === 4) {
    const nativeCanvas = document.querySelector('[data-testid="envelope-native-canvas"]');
    const userCanvas = document.querySelector('[data-testid="envelope-user-canvas"]');
    if (nativeCanvas) {
      drawWaveformCanvas(nativeCanvas, getMainWaveformPeaks(), {
        progress: audio.isPlaying && dur > 0 ? cur / dur : 0,
        showPlayhead: audio.isPlaying,
      });
    }
    if (userCanvas) {
      const rec = state.recording;
      let selfProg = 0;
      if (rec.playingSelf && audio.ctx && rec.selfDurationSec > 0) {
        selfProg = Math.max(0, Math.min(1, (audio.ctx.currentTime - rec.selfStartCtxTime) / rec.selfDurationSec));
      }
      const userTone = rec.fluency
        ? rec.fluency.passed
          ? waveColors.pass
          : waveColors.retry
        : waveColors.neutral;
      drawWaveformCanvas(userCanvas, rec.peaks, {
        progress: rec.playingSelf ? selfProg : 1,
        playedColor: userTone,
        unplayedColor: waveColors.track,
        showPlayhead: rec.playingSelf,
      });
    }

    if (state.chorusing.enabled && state.chorusing.phase === 'gap') {
      const elapsed = performance.now() - state.chorusing.gapStartTs;
      const remain = Math.max(0, state.chorusing.gapTotalMs - elapsed);
      const fill = document.getElementById('chorusing-fill');
      const label = document.getElementById('chorusing-label');
      if (fill && state.chorusing.gapTotalMs > 0) {
        fill.style.width = `${Math.min(100, (elapsed / state.chorusing.gapTotalMs) * 100).toFixed(1)}%`;
      }
      if (label) {
        label.textContent = t('stage4.chorusingSpeakGap', {
          remain: (remain / 1000).toFixed(1),
          total: (state.chorusing.gapTotalMs / 1000).toFixed(1),
        });
      }
    }
  }

  requestAnimationFrame(renderFrameLoop);
}

// ============================================================================
// Data Loading & Segment Lifecycle
// ============================================================================
async function init() {
  setLocale(getLocale());
  applyStaticI18n();
  bindShellEvents();
  initMicInput();
  bindGlobalKeyboard();
  requestAnimationFrame(renderFrameLoop);

  try {
    const data = await api.listClips();
    state.clips = Array.isArray(data.clips) ? data.clips : [];
    if (state.clips.length > 0) {
      state.clipLoadState = 'ready';
      const last = state.session.lastClip(state.clips);
      await selectClip((last || state.clips[0]).id, { resume: Boolean(last) });
    } else {
      state.clipLoadState = 'empty';
      renderAll();
    }
    restoreYoutubeImport();
  } catch (err) {
    state.clipLoadState = 'offline';
    setStatus(t('status.backendFailed', { error: err.message }), 'error', 0);
    renderAll();
  }
}

function useStudyLibrary(key) {
  if (!key || state.libraryKey === key) return;
  if (state.libraryKey) {
    // A restarted host may reuse IDs. Keep this page, its callbacks and caches
    // bound to the original library until startup reads the new index.
    state.selection = null;
    document.body.inert = true;
    window.location.reload();
    throw new Error('Library changed');
  }
  state.trash = null;
  state.libraryKey = key;
  state.librarySearch = '';
  state.favoritesOnly = false;
  state.session = studySession(key, () => {
    setStatus(t('status.sessionOnly'), 'error', 6000);
  });
}

function timecode(ms) {
  const fraction = String(ms % 1000).padStart(3, '0').replace(/0+$/, '');
  return formatSecTimecode(Math.floor(ms / 1000)) + (fraction ? '.' + fraction : '');
}

function rangeLabel(range) {
  return range ? timecode(range.startMs) + ' – ' + timecode(range.endMs) : t('range.continuous');
}

// Navigation may have to wait for speech in a missing batch. New navigation,
// changes to the form, or a different clip cancel the pending destination.
let pendingJump = null;

function waitForTranscript(startMs, endMs, backward, retry) {
  const at = transcriptionGap(state.clip, startMs, endMs, backward);
  if (at === null) return false;
  pendingJump = { at, retry };
  void resumeTranscript();
  return true;
}

function onTranscriptUpdated() {
  // Transcript updates can replace old slice endpoints before they are used.
  const segments = state.clip.segments;
  if (!segments.some(s => s.id === state.sliceStartId)) state.sliceStartId = segments[0]?.id;
  if (!segments.some(s => s.id === state.sliceEndId)) state.sliceEndId = segments.at(-1)?.id;
  if (!pendingJump) return;
  const { at, retry } = pendingJump;
  if (transcriptionGap(state.clip, at, at + 1) !== null) return;
  pendingJump = null;
  retry();
}

function practiceRange(range, jumpMs = null) {
  if (state.selection?.loading) return;
  pendingJump = null;
  state.ytImport.autoSelect = false;
  const clip = state.clip;
  const saved = jumpMs === null ? state.session.position(clip, true, range) : null;
  const start = jumpMs ?? range?.startMs ?? 0;
  const end = range?.endMs ?? clip.duration_ms;
  const index = saved?.index ?? clip.segments.findIndex(s =>
    s.original_end_ms > start && s.original_start_ms < end);
  const until = index < 0 ? end : Math.max(start + 1, clip.segments[index].original_start_ms);
  if (!saved && waitForTranscript(start, until, false, () => practiceRange(range, jumpMs))) return;
  if (index < 0) return setStatus(t('range.empty'), 'info');

  state.practiceRange = range;
  state.previewSlice = false;
  state.rangeEdit = null;
  state.stage = saved?.stage ?? 2;
  if (state.stage === 4) {
    state.cueLevel = 3;
    void refreshMicInputs();
  }
  void goToSegment(index, { force: true, opening: true });
}

function seekPreview(targetMs) {
  if (pendingClipOpen()) return;
  pendingJump = null;
  state.ytImport.autoSelect = false;
  const clip = state.clip;
  const index = clip.segments.findIndex(s => s.original_end_ms > targetMs);
  const until = index < 0 ? clip.duration_ms : Math.max(targetMs + 1, clip.segments[index].original_start_ms);
  if (waitForTranscript(targetMs, until, false, () => seekPreview(targetMs))) return;
  if (index < 0) return setStatus(t('range.empty'), 'info');
  const { first, last } = rangeBounds(clip.segments, state.practiceRange);
  if (index < first || index > last) state.practiceRange = null;
  state.previewSlice = false;
  state.rangeEdit = null;
  goToSegment(index, { force: true, autoPlay: true });
}

function rangeForm(clip) {
  const whole = { startMs: 0, endMs: clip.duration_ms };
  const options = [{ range: whole, label: t('range.continuous') }];
  for (const chapter of clip.youtube?.chapters || []) {
    const startMs = chapter.start_sec * 1000;
    const endMs = Math.min(clip.duration_ms, chapter.end_sec * 1000);
    if (startMs >= 0 && startMs < endMs) {
      options.push({ range: { startMs, endMs }, label: timecode(startMs) + ' · ' + chapter.title });
    }
  }
  for (const range of state.session.ranges(clip.id)) {
    if (!options.some(o => sameRange(range, o.range))) options.push({ range, label: rangeLabel(range) });
  }
  const current = state.practiceRange || whole;
  const input = (name, value) => el('input', {
    className: 'field-input mono', type: 'text', value,
    dataset: { testid: 'range-' + name }, placeholder: 'mm:ss', onInput: () => edit(-1),
  });
  const start = input('start', state.rangeEdit?.start ?? timecode(current.startMs));
  const end = input('end', state.rangeEdit?.end ?? timecode(current.endMs));
  const preset = el('select', {
    className: 'field-select', dataset: { testid: 'range-preset' },
    onChange: e => {
      const index = Number(e.target.value);
      const { range } = options[index];
      start.value = timecode(range.startMs);
      end.value = timecode(range.endMs);
      edit(index);
    },
  }, [
    el('option', { value: -1, disabled: true, text: t('range.custom') }),
    ...options.map(({ label }, i) => el('option', { value: i, text: label })),
  ]);
  preset.value = String(state.rangeEdit?.index ?? options.findIndex(o => sameRange(o.range, current)));
  function edit(index) {
    pendingJump = null;
    renderTranscription();
    keepEditingClip();
    preset.value = String(index);
    state.rangeEdit = { start: start.value, end: end.value, index };
  }
  function submit(jump) {
    const startMs = parseTimecode(start.value);
    const endMs = jump ? whole.endMs : parseTimecode(end.value);
    if (!(startMs < endMs && endMs <= whole.endMs)) {
      return setStatus(t('range.invalid', { end: timecode(whole.endMs) }), 'error');
    }
    const range = { startMs, endMs };
    if (jump) practiceRange(null, startMs);
    else practiceRange(sameRange(range, whole) ? null : range);
  }
  return el('form', {
    className: 'slice-form', onSubmit: e => { e.preventDefault(); submit(false); },
  }, [
    el('label', { className: 'field-label' }, [t('range.heading'), preset]),
    el('div', { className: 'field-row' }, [
      el('label', { className: 'field-label' }, [t('range.start'), start]),
      el('label', { className: 'field-label' }, [t('range.end'), end]),
    ]),
    el('div', { className: 'section-head-actions' }, [
      el('button', {
        type: 'submit', className: 'btn btn-primary',
        dataset: { testid: 'range-practice' }, text: t('range.practice'),
      }),
      el('button', {
        type: 'button', className: 'btn', onClick: () => submit(true),
        dataset: { testid: 'range-jump' }, text: t('range.jump'),
      }),
    ]),
  ]);
}

// Bind writes to the library that supplied this snapshot, even across host restarts.
function clipProgress(data) {
  return data.progress && data.library_key ? { ...data.progress, library_key: data.library_key } : null;
}

function rememberPosition() {
  state.session.remember(state.clip, currentSegment(), state.stage, state.practiceRange);
  const key = state.progress?.keys[state.segmentIdx];
  if (state.stage !== 1 && state.clip?.transcription && key) {
    void apiJson('/api/clips/' + enc(state.clip.id) + '/practice', {
      method: 'PUT', body: JSON.stringify({ library_key: state.progress.library_key, key }),
    }).catch(() => setStatus(t('transcription.pinFailed'), 'error'));
  }
}

// An auto-selected import is already opening while its library index refreshes.
// During download, or after opting out of auto-selection, keep the old clip usable.
function pendingClipOpen() {
  if (state.selection?.loading) return state.selection;
  return state.ytImport.autoSelect ? state.ytImport.opening : null;
}

// Editing an existing slice takes priority over an automatic import handoff.
// It must not cancel a clip the learner explicitly chose.
function keepEditingClip() {
  if (!state.ytImport.autoSelect) return;
  const opening = pendingClipOpen();
  state.ytImport.autoSelect = false;
  if (opening?.fromImport) state.selection = null;
  if (opening) renderProgress();
}

async function selectClip(clipId, opts = {}) {
  if (opts.fromImport && !state.ytImport.autoSelect) return;
  pendingJump = null;
  const selection = { clipId, loading: true, fromImport: opts.fromImport, requested: opts.requested };
  state.selection = selection;
  renderProgress();
  if (!opts.fromImport) state.ytImport.autoSelect = false;
  cancelRecording();
  stopChorusing();
  audio.stopAll(true);
  releasePeek(true);

  try {
    // A new clip can include a segment whose mark is still being saved.
    if (state.progressWrite) await state.progressWrite;
    const data = await api.getClip(clipId);
    if (selection !== state.selection) return;
    if (opts.fromImport && !state.ytImport.autoSelect) return;
    if (data?.clip?.id !== clipId || !Array.isArray(data.clip.segments)) {
      throw new Error(t('status.invalidClip'));
    }
    // An imported clip can open even when both library list requests failed.
    useStudyLibrary(data.library_key);
    if (opts.fromImport) state.stage1RevealText = false;
    // Clear any previous buffer before switching the active clip.
    audio.stopAll(true);
    state.activeClipId = clipId;
    state.clip = data.clip;
    state.progress = clipProgress(data);
    if (state.clip.transcription) updateTranscriptRow(state.clip, data.progress);
    watchTranscript(opts.transcriptionJob);
    selection.loading = false;
    state.clipWaveformPeaks = Array.isArray(data.waveform_peaks) ? data.waveform_peaks : [];
    state.blindspots = Array.isArray(data.blindspots) ? data.blindspots : [];
    state.blindspotsMarkdown = '';
    const saved = state.session.position(state.clip, opts.practice);
    if (opts.remember !== false && !matchesLibrary(state.clip)) {
      state.librarySearch = '';
      state.favoritesOnly = false;
    }
    pendingJump = null;
    state.practiceRange = saved?.range ?? null;
    state.previewSlice = false;
    state.rangeEdit = null;
    state.segmentIdx = saved?.index ?? 0;
    state.segmentWaveform = null;
    resetGrade();
    state.clozeHint = null;
    state.spoiler = { mode: 'hidden' };
    state.coach = { key: null, data: null, loading: false, error: null };
    state.cues = { key: null, data: null, loading: false, error: null };
    resetRecordingForSegment();

    const segs = state.clip?.segments || [];
    state.sliceStartId = segs[0]?.id ?? null;
    state.sliceEndId = segs[Math.min(segs.length - 1, 5)]?.id ?? segs[segs.length - 1]?.id ?? null;
    state.sliceTitle = '';

    if (selection.requested) {
      state.stage = selection.requested.stage;
      if (state.stage === 4) state.cueLevel = 3;
    } else if ((opts.resume || opts.practice) && saved) {
      state.stage = saved.stage;
      // A restored recitation starts concealed and never opens the microphone.
      if (state.stage === 4) state.cueLevel = 3;
    } else if (opts.autoStage) {
      state.stage = opts.autoStage;
    }
    if (opts.remember !== false) rememberPosition();

    renderAll();
    if (state.stage === 4) void refreshMicInputs();
    await onActiveSegmentChanged({ autoPlay: selection.requested?.autoPlay ?? opts.autoPlay });
    if (selection === state.selection && state.stage === 2) focusDictationInput();
  } catch (err) {
    if (selection !== state.selection) return;
    // A missing recording in the last clip must not block the rest of the library.
    if (!state.clip) {
      state.stage = 1;
      renderAll();
    }
    setStatus(t('status.clipLoadFailed', { error: err.message }), 'error');
    return false;
  } finally {
    selection.loading = false;
    renderProgress();
  }
}

function cancelRecording() {
  const rec = state.recording;
  if (rec.status === 'idle') return;
  rec.mic?.release();
  // Invalidate pending capture and analysis callbacks, preserving completed playback.
  state.recording = { ...rec, status: 'idle', mic: null };
  if (dom.statusMessage.textContent === t('status.recordingLive')) setStatus('');
  updateStage4RecControls();
  if (rec.status === 'analyzing') renderStage4Fluency();
}

function resetRecordingForSegment() {
  state.micInput.issue = '';
  cancelRecording();
  audio.stopSelf();
  state.recording = {
    status: 'idle',
    mic: null,
    pcm16k: null,
    buffer: null,
    peaks: [],
    fluency: null,
    playingSelf: false,
    selfStartCtxTime: 0,
    selfDurationSec: 0,
  };
}

async function setStage(nextStage) {
  const s = Number(nextStage);
  if (![1, 2, 3, 4].includes(s)) return;
  if (queueStageForSelection(s)) return;
  if (state.stage === s) {
    if (s === 2) focusDictationInput();
    return;
  }

  pendingJump = null;
  if (state.stage === 1) state.ytImport.autoSelect = false;
  // Leaving Stage 4 stops chorusing & active recording
  if (state.stage === 4) {
    stopChorusing();
    cancelRecording();
    audio.stopSelf();
    state.micInput.issue = '';
  }

  // Always enforce clean Spoiler Guard reset on stage transition
  releasePeek(true);
  if (state.stage === 2) resetGrade({ collapse: true });
  if (s === 2) {
    state.spoiler = { mode: 'hidden' };
  }

  if (state.stage === 3 || s === 3) audio.stopNative(true);
  if (s === 3) state.coach = { key: null };
  state.stage = s;
  rememberPosition();
  renderAll();
  if (s === 1) void refreshProgressList();
  if (s === 4) void refreshMicInputs();
  await loadStageResources();

  if (s === 2) {
    focusDictationInput();
  }
}

async function goToSegment(nextIdx, opts = {}) {
  if (pendingClipOpen()) return;
  const segs = state.clip?.segments || [];
  if (segs.length === 0) return;
  pendingJump = null;
  const { first, last } = rangeBounds(segs, state.practiceRange);
  if (!opts.force) {
    const backward = nextIdx < state.segmentIdx;
    const low = state.practiceRange?.startMs ?? 0;
    const high = state.practiceRange?.endMs ?? state.clip.duration_ms;
    const next = nextIdx >= first && nextIdx <= last ? segs[nextIdx] : null;
    const start = backward ? Math.max(low, next?.original_end_ms ?? low) : currentSegment().original_end_ms;
    const end = backward ? currentSegment().original_start_ms : Math.min(high, next?.original_start_ms ?? high);
    if (waitForTranscript(start, end, backward,
      () => goToSegment(state.segmentIdx + (backward ? -1 : 1), opts))) return;
    if (!next) {
      if (!backward) setStatus(t('status.finalSegment'), 'ok', 3200);
      return;
    }
  }
  if (nextIdx === state.segmentIdx && !opts.force) return;

  // Enforce zero-leakage Spoiler Guard reset BEFORE updating segment!
  releasePeek(true);
  state.spoiler = { mode: 'hidden' };
  resetGrade();
  state.clozeHint = null;
  cancelChorusingTimer();
  audio.stopAll(true);

  state.segmentIdx = nextIdx;
  rememberPosition();
  resetRecordingForSegment();
  updateShellHeaderAndTelemetry();

  if (state.stage === 2 && !opts.opening) {
    syncStage2OnSegmentChange();
  } else {
    renderStageContent();
    if (state.stage === 2) focusDictationInput();
  }

  await onActiveSegmentChanged({ autoPlay: Boolean(opts.autoPlay) });
}

async function onActiveSegmentChanged(opts = {}) {
  const seg = currentSegment();
  if (!state.activeClipId || !seg) return;
  const clipId = state.activeClipId;
  const segId = seg.id;

  // Load 120-bar segment waveform in background
  api
    .getSegmentWaveform(clipId, segId, 120)
    .then((wf) => {
      if (state.activeClipId === clipId && currentSegment()?.id === segId) {
        state.segmentWaveform = {
          clipId,
          segId,
          peaks: Array.isArray(wf.peaks) ? wf.peaks : [],
          start_ms: wf.start_ms,
          end_ms: wf.end_ms,
          duration_ms: wf.duration_ms,
        };
      }
    })
    .catch(() => {});

  await loadStageResources();

  if (opts.autoPlay && seg === currentSegment() && !pendingClipOpen()) {
    await audio.replay();
  }
}

async function loadStageResources() {
  const seg = currentSegment();
  if (!state.activeClipId || !seg) return;
  const clipId = state.activeClipId;
  const key = segKey(clipId, seg);

  if (state.stage === 2 && state.dictationMode === 'cloze') {
    await ensureClozeScaffold();
  }

  if (state.stage === 3) {
    if (state.coach.key !== key) {
      const pending = { key, data: null, loading: true, error: null };
      state.coach = pending;
      renderStage3Coach();
      pending.ready = api.getSegmentCoach(clipId, seg.id)
        .then((data) => {
          if (state.coach === pending) {
            state.coach = { key, data, loading: false, error: null };
            if (state.stage === 3) {
              renderStage3Context();
              renderStage3Coach();
              onlineCoach.prepare();
            }
          }
        })
        .catch((err) => {
          if (state.coach === pending) {
            state.coach = { key, data: null, loading: false, error: err.message };
            if (state.stage === 3) {
              renderStage3Context();
              renderStage3Coach();
            }
          }
        });
    }
    refreshBlindspots(clipId);
  }

  if (state.stage === 4) {
    if (state.cues.key !== key) {
      state.cues = { key, data: null, loading: true, error: null };
      renderStage4CueBox();
      api
        .getSegmentCues(clipId, seg.id)
        .then((data) => {
          if (state.cues.key === key) {
            state.cues = { key, data, loading: false, error: null };
            if (state.stage === 4) renderStage4CueBox();
          }
        })
        .catch((err) => {
          if (state.cues.key === key) {
            state.cues = { key, data: null, loading: false, error: err.message };
            if (state.stage === 4) renderStage4CueBox();
          }
        });
    }
  }
}

async function refreshBlindspots(clipId = state.activeClipId) {
  if (!clipId) return;
  try {
    const data = await api.getBlindspots(clipId);
    if (state.activeClipId !== clipId) return;
    state.blindspots = Array.isArray(data.blindspots) ? data.blindspots : [];
    state.blindspotsMarkdown = typeof data.markdown === 'string' ? data.markdown : '';
    updateClipBlindspotCount(clipId, state.blindspots.length);
    if (state.stage === 3) {
      renderStage3Blindspots();
    }
  } catch (err) {
    setStatus(t('status.blindspotsSyncFailed', { error: err.message }), 'error');
  }
}

function updateClipBlindspotCount(clipId, count) {
  const item = state.clips.find((c) => c.id === clipId);
  if (item) item.blindspot_count = count;
}

async function setSpeed(nextSpeed) {
  const snapped = SPEEDS.reduce((best, cur) =>
    Math.abs(cur - nextSpeed) < Math.abs(best - nextSpeed) ? cur : best
  );
  if (Math.abs(snapped - state.speed) < 0.001) return;

  const resume = audio.wantsPlayback;
  // Keep the same point in the original audio, including while a new buffer loads.
  const offset = audio.getCurrentTime() * state.speed / snapped;
  audio.pausedOffsetSec = offset;
  state.speed = snapped;
  audio.activeKey = null;
  audio.activeBuffer = null;
  updateShellHeaderAndTelemetry();
  setStatus(t('status.speedSet', { speed: state.speed.toFixed(1) }), 'info', 1400);

  if (resume) await audio.playFrom(offset);
}

function stepSpeed(delta) {
  const idx = SPEEDS.findIndex((s) => Math.abs(s - state.speed) < 0.01);
  const nextIdx = Math.max(0, Math.min(SPEEDS.length - 1, (idx === -1 ? 3 : idx) + delta));
  setSpeed(SPEEDS[nextIdx]);
}

// ============================================================================
// Stage 2: True Zero-Leakage Spoiler Guard & Grading
// ============================================================================
async function requestPeek(level) {
  if (state.stage !== 2) return;
  if (state.spoiler.mode === 'unlocked') return;
  const seg = currentSegment();
  if (!state.activeClipId || !seg) return;

  const clamped = Math.max(1, Math.min(4, level));
  const seq = ++state.peekSeq;
  const cacheKey = `${state.activeClipId}:${seg.id}:${clamped}`;

  const cached = state.hintCache.get(cacheKey);
  if (cached) {
    if (!state.altHeld || state.stage !== 2) return;
    state.spoiler = { mode: 'peeking', level: clamped, text: cached.hint_text, loading: false };
    updateStage2SpoilerDom();
    return;
  }

  state.spoiler = { mode: 'peeking', level: clamped, text: null, loading: true };
  updateStage2SpoilerDom();

  try {
    const data = await api.getSegmentHint(state.activeClipId, seg.id, clamped);
    // Strict async race guard: NEVER write into DOM if Alt was already released or segment changed!
    if (seq !== state.peekSeq || !state.altHeld || state.stage !== 2 || state.spoiler.mode !== 'peeking') {
      return;
    }
    state.hintCache.set(cacheKey, data);
    state.spoiler = { mode: 'peeking', level: clamped, text: data.hint_text || '', loading: false };
    updateStage2SpoilerDom();
  } catch (err) {
    if (seq === state.peekSeq && state.spoiler.mode === 'peeking') {
      releasePeek(true);
      setStatus(t('status.hintUnavailable', { error: err.message }), 'error');
    }
  }
}

function releasePeek(silent = false) {
  state.altHeld = false;
  state.peekSeq++;
  if (state.spoiler.mode === 'peeking') {
    state.spoiler = { mode: 'hidden' };
  }
  // Unconditionally wipe peek DOM strip immediately!
  const strip = document.querySelector('[data-testid="spoiler-peek-strip"]');
  if (strip) strip.replaceChildren();
  if (!silent && state.stage === 2) {
    updateStage2SpoilerDom();
  }
}

async function toggleUnlockCurrentSegment() {
  if (state.stage !== 2) return;
  const seg = currentSegment();
  if (!state.activeClipId || !seg) return;

  if (state.spoiler.mode === 'unlocked') {
    state.spoiler = { mode: 'hidden' };
    resetGrade({ collapse: true });
    renderStage2Diff();
    updateStage2SpoilerDom();
    return;
  }

  releasePeek(true);
  let fullText = seg.text || '';
  if (!fullText) {
    try {
      const h4 = await api.getSegmentHint(state.activeClipId, seg.id, 4);
      fullText = h4.hint_text || '';
    } catch {
      fullText = '';
    }
  }
  state.spoiler = { mode: 'unlocked', text: fullText };
  updateStage2SpoilerDom();
}

async function ensureClozeScaffold() {
  const seg = currentSegment();
  if (!state.activeClipId || !seg) return;
  const key = segKey();
  if (state.clozeHint && state.clozeHint.key === key) {
    updateStage2ClozeDom();
    return;
  }
  try {
    const data = await api.getSegmentHint(state.activeClipId, seg.id, 1);
    if (segKey() === key && state.dictationMode === 'cloze') {
      state.clozeHint = { key, text: data.hint_text || '' };
      updateStage2ClozeDom();
    }
  } catch {
    // non-fatal
  }
}

function toggleDictationMode() {
  state.dictationMode = state.dictationMode === 'full' ? 'cloze' : 'full';
  if (state.stage === 2) {
    const toggleBtn = document.querySelector('[data-testid="dictation-mode-toggle"]');
    if (toggleBtn) {
      toggleBtn.textContent = state.dictationMode === 'cloze' ? t('stage2.modeCloze') : t('stage2.modeFull');
      toggleBtn.classList.toggle('is-accent', state.dictationMode === 'cloze');
    }
    if (state.dictationMode === 'cloze') {
      ensureClozeScaffold();
    } else {
      updateStage2ClozeDom();
    }
    focusDictationInput();
  }
}

let gradeRequest = 0;

function resetGrade({ collapse = false } = {}) {
  ++gradeRequest; // A pending response must not reveal a hidden or edited answer.
  const grade = state.lastGrade;
  if (!grade) return;
  if (dom.statusMessage.textContent === grade.message) setStatus('');
  if (collapse) grade.collapsed = true;
  else state.lastGrade = null;
}

async function submitDictationGrade() {
  const seg = currentSegment();
  if (!state.activeClipId || !seg || state.selection?.loading) return;
  const input = document.getElementById('dictation-input');
  if (!input?.draft || input.draft.other !== null) return;
  const answer = input.value;
  const hypothesis = answer.trim();
  const key = segKey();
  const range = state.practiceRange;

  // If already passed on exact same text, Enter advances to next segment & starts playback!
  if (
    state.lastGrade &&
    state.lastGrade.key === key &&
    state.lastGrade.report?.passed &&
    state.lastGrade.answer === answer
  ) {
    await advanceToNextSegmentAndPlay();
    return;
  }

  if (!hypothesis) {
    setStatus(t('status.typeFirst'), 'info', 2200);
    return;
  }

  const request = ++gradeRequest;
  const isCurrent = () => request === gradeRequest && input.isConnected && input.value === answer &&
    segKey() === key && sameRange(range, state.practiceRange);
  try {
    await input.draft.ready;
    if (!isCurrent() || input.draft.other !== null) return;
    const data = await api.gradeSegment(state.activeClipId, seg.id, hypothesis);
    if (!isCurrent()) return;
    const report = data.report || {};
    if (report.passed) await input.draft.clearPassed(isCurrent);
    if (!isCurrent()) return;
    if (input.draft.refresh() || input.draft.other !== null) {
      updateDraftEditor(input);
      return;
    }
    if (report.passed) {
      setStatus(t('status.gradePass'), 'ok', 2800);
    } else {
      setStatus(
        t('status.gradeIssues', { count: report.hard_token_errors ?? report.issues?.length ?? 1 }),
        'info',
        2800
      );
    }
    state.lastGrade = { key, answer, hypothesis, report, message: dom.statusMessage.textContent };
    updateStage2SpoilerDom();
    if (Array.isArray(data.blindspots)) {
      state.blindspots = data.blindspots;
      updateClipBlindspotCount(state.activeClipId, data.blindspots.length);
    }
    renderStage2Diff();
    if (document.activeElement === input && input.value.trim() === hypothesis) {
      dom.stageViewport.querySelector('.diff-issue-chip')?.scrollIntoView({ block: 'nearest' });
    }
  } catch (err) {
    if (!isCurrent()) return;
    setStatus(t('status.gradeFailed', { error: err.message }), 'error');
  }
}

async function advanceToNextSegmentAndPlay() {
  await goToSegment(state.segmentIdx + 1, { autoPlay: true });
}

// 4-Tier Diff Classification & Alignment
function classifyDiffTier(rawTier) {
  return translateDiffTier(rawTier);
}

function formatAcceptedNote(raw) {
  return translateAcceptedNote(raw);
}

function diffWords(words = []) {
  return words.map((word) =>
    word === 'is/has' || word === 'had/would'
      ? word.replace('/', getLocale() === 'zh' ? ' 或 ' : ' or ')
      : word
  ).join(' ');
}

function buildInlineDiffTokens(report, hypothesis) {
  const issues = Array.isArray(report.issues) ? report.issues : [];
  const refText = String(report.revealed_text || currentSegment()?.text || '').trim();
  const refWords = refText ? refText.split(/\s+/) : [];

  if (report.passed || issues.length === 0) {
    const words = refWords.length ? refWords : String(hypothesis || '').trim().split(/\s+/).filter(Boolean);
    return words.map((w) => ({ color: 'green', text: w }));
  }

  if (!refWords.length || issues.some((iss) => !Number.isInteger(iss.ref_index))) {
    return issues.map((iss) => {
      const meta = classifyDiffTier(iss.tier);
      const refStr = diffWords(iss.ref_tokens);
      const hypStr = diffWords(iss.hyp_tokens);
      return { color: meta.color, text: refStr || hypStr, strike: refStr && hypStr ? hypStr : '' };
    });
  }

  // The grader aligns normalized speech, so several edits may point to a
  // single printed word. Keep that word intact and show each detail below.
  const byWord = new Map();
  for (const issue of issues) {
    if (!byWord.has(issue.ref_index)) byWord.set(issue.ref_index, []);
    byWord.get(issue.ref_index).push(issue);
  }
  const tokens = [];
  const entered = String(hypothesis || '').trim().split(/\s+/);
  for (let i = 0; i <= refWords.length; i++) {
    const edits = [];
    for (const issue of byWord.get(i) || []) {
      if (issue.ref_tokens.length || issue.in_word_extra) edits.push(issue);
      else tokens.push({ color: 'red', strike: diffWords(issue.hyp_tokens) });
    }
    if (i === refWords.length) break;
    if (!edits.length) {
      tokens.push({ color: 'green', text: refWords[i] });
      continue;
    }
    // An insertion between "it" and "is" belongs inside "it's". Show the
    // learner's actual phrasing alongside the original contraction.
    const inner = edits.map((issue) => issue.in_word_extra).filter(Array.isArray);
    if (inner.length) {
      const start = inner[0][0];
      const extras = new Set(inner.map(([, index]) => index));
      const context = entered.slice(start, inner.at(-1)[2] + 1).map((word, j) => ({
        word, extra: extras.has(start + j),
      }));
      tokens.push({ color: 'red', context, text: refWords[i] });
      continue;
    }
    const colors = edits.map((issue) => classifyDiffTier(issue.tier).color);
    const color = colors.includes('red') ? 'red' : colors.includes('orange') ? 'orange' : colors[0];
    const strike = diffWords(edits.flatMap((issue) => issue.hyp_tokens));
    const omitted = !strike && edits.length === edits[0].ref_word_parts;
    tokens.push({ color, strike, text: omitted ? `+${refWords[i]}` : refWords[i] });
  }
  return tokens;
}

// ============================================================================
// Stage 4: Chorusing Loop & Mic Recording / Fluency
// ============================================================================
function cancelChorusingTimer(nextPhase = 'idle') {
  if (state.chorusing.timerId !== null) {
    clearTimeout(state.chorusing.timerId);
    state.chorusing.timerId = null;
  }
  if (state.chorusing.phase !== nextPhase) {
    state.chorusing.phase = nextPhase;
    updateChorusingUi();
  }
}

function stopChorusing() {
  cancelChorusingTimer();
  state.chorusing.enabled = false;
  state.chorusing.phase = 'idle';
  updateChorusingUi();
}

function onChorusingAudioEnd() {
  if (!state.chorusing.enabled || state.stage !== 4 || isCapturingAudio()) {
    return;
  }
  const segMs = Math.max(800, Math.round(audio.getDuration() * 1000));
  const gapMs = Math.max(1200, Math.round(segMs * 1.5));
  state.chorusing.phase = 'gap';
  state.chorusing.gapStartTs = performance.now();
  state.chorusing.gapTotalMs = gapMs;
  updateChorusingUi();

  state.chorusing.timerId = setTimeout(() => {
    state.chorusing.timerId = null;
    if (!state.chorusing.enabled || state.stage !== 4 || isCapturingAudio()) {
      return;
    }
    audio.playFrom(0);
  }, gapMs);
}

async function toggleChorusing() {
  if (state.stage !== 4 || !currentSegment() || isCapturingAudio()) return;
  if (state.chorusing.enabled) {
    stopChorusing();
    audio.stopNative();
    return;
  }
  if (pendingClipOpen()) return;
  state.chorusing.enabled = true;
  await audio.playFrom(0);
}

async function toggleRecording() {
  if (state.stage !== 4) return;
  const seg = currentSegment();
  if (!state.activeClipId || !seg) return;

  const rec = state.recording;
  if (rec.status === 'recording') {
    const pcm16k = rec.mic.stop();
    rec.mic = null;
    setStatus('');
    if (!pcm16k || pcm16k.length < TARGET_REC_SR * 0.08) {
      state.recording.status = 'idle';
      updateStage4RecControls();
      setStatus(t('status.recTooShort'), 'info', 2600);
      return;
    }

    if (isPcmSilent(pcm16k)) {
      resetRecordingForSegment();
      state.micInput.issue = 'silent';
      updateStage4RecControls();
      renderStage4Fluency();
      return;
    }

    const ctx = audio.ensureContext();
    const recBuf = ctx.createBuffer(1, pcm16k.length, TARGET_REC_SR);
    recBuf.copyToChannel(pcm16k, 0);

    rec.pcm16k = pcm16k;
    rec.buffer = recBuf;
    rec.peaks = computeRmsPeaks(pcm16k, 120);
    rec.fluency = null;
    rec.status = 'analyzing';
    updateStage4RecControls();
    renderStage4Fluency();

    try {
      const report = await api.analyzeFluency(state.activeClipId, seg.id, pcm16k);
      if (state.recording === rec) {
        rec.fluency = report;
        rec.status = 'idle';
        updateStage4RecControls();
        renderStage4Fluency();
        const flagLabels = translateFluencyFlags(report)
          .map((item) => item.text)
          .join(' · ');
        setStatus(
          report.passed ? t('status.fluencyPass') : t('status.fluencyFlags', { flags: flagLabels }),
          report.passed ? 'ok' : 'info',
          3600
        );
      }
    } catch (err) {
      if (state.recording !== rec) return;
      rec.status = 'idle';
      updateStage4RecControls();
      renderStage4Fluency();
      setStatus(t('status.fluencyFailed', { error: err.message }), 'error');
    }
    return;
  }

  // Start recording
  if (rec.status !== 'idle' || document.hidden || pendingClipOpen()) return;
  // Invalidate in-flight playback before the first device or permission wait.
  stopChorusing();
  audio.stopAll(false);
  rec.status = 'starting';
  const input = state.micInput;
  if (input.missing) {
    updateStage4RecControls();
    await refreshMicInputs();
    if (state.recording !== rec) return;
    if (input.missing || state.stage !== 4 || document.hidden) {
      cancelRecording();
      return;
    }
  }
  input.issue = '';
  rec.mic = new MicRecorder(() => {
    if (state.recording === rec && rec.status === 'recording') toggleRecording();
  }, () => {
    if (state.recording !== rec) return;
    input.issue = 'ended';
    cancelRecording();
    void refreshMicInputs();
  });
  updateStage4RecControls();
  try {
    await rec.mic.start(input.selected);
    if (state.recording !== rec) return;
    rec.status = 'recording';
    void refreshMicInputs();
    updateStage4RecControls();
    setStatus(t('status.recordingLive'), 'info', 0);
  } catch (err) {
    if (state.recording !== rec) return;
    cancelRecording();
    if (input.selected && ['NotFoundError', 'OverconstrainedError'].includes(err.name)) {
      input.issue = 'offline';
      updateMicInput();
      void refreshMicInputs();
      return;
    }
    setStatus(
      t('status.micUnavailable', { error: err.message || t('status.micPermissionDenied') }),
      'error',
      4200
    );
  }
}

async function playSelfRecording() {
  if (state.stage !== 4 || isCapturingAudio() || pendingClipOpen()) return;
  if (!state.recording.buffer) {
    setStatus(t('status.noRecording'), 'info', 2400);
    return;
  }
  await audio.playSelf(state.recording.buffer);
}

function setCueLevel(level) {
  const clamped = Math.max(0, Math.min(3, Number(level) || 0));
  state.cueLevel = clamped;
  if (state.stage === 4) {
    document.querySelectorAll('.cue-tab').forEach((btn) => {
      const active = Number(btn.dataset.cueLevel) === clamped;
      btn.classList.toggle('is-active', active);
      btn.setAttribute('aria-pressed', String(active));
    });
    renderStage4CueBox();
  }
}

// ============================================================================
// Rendering: Static Shell Header, Bilingual Hot-Switch & Footer Telemetry
// ============================================================================
function syncThemeControls() {
  const dark = document.documentElement.dataset.theme === 'dark';
  const system = document.documentElement.dataset.themeMode === 'system';
  dom.theme.setAttribute('aria-checked', String(dark));
  dom.theme.title = t(dark ? 'theme.toLight' : 'theme.toDark');
  dom.themeSystem.setAttribute('aria-pressed', String(system));
  dom.themeSystem.title = t(system ? 'theme.pin' : 'theme.system');
}

function applyStaticI18n() {
  const locale = getLocale();
  const isBilingual = locale === 'zh' && getLabelStyle() === 'bilingual';

  document.documentElement.lang = locale === 'zh' ? 'zh-CN' : 'en';
  document.title = t('app.title');

  dom.themeControls.setAttribute('aria-label', t('topbar.theme'));
  dom.theme.setAttribute('aria-label', t('theme.dark'));
  dom.themeSystem.setAttribute('aria-label', t('theme.system'));
  syncThemeControls();

  dom.readingSize.setAttribute('aria-label', t('topbar.readingSize'));
  dom.readingSize.title = t('topbar.readingSize');
  for (const option of dom.readingSize.options) {
    option.textContent = t('topbar.' + option.value);
  }

  dom.clipBadge.title = t('topbar.clipBadgeTitle');
  if (dom.stageRail) {
    dom.stageRail.setAttribute('aria-label', t('topbar.stageRailAria'));
    dom.stageRail.classList.toggle('is-bilingual', isBilingual);
  }

  dom.stageTabs.forEach((btn) => {
    const stageNum = Number(btn.dataset.stage);
    const parts = getStageTabParts(stageNum);
    btn.title = parts.title;
    const labelEl = btn.querySelector('.stage-label');
    if (labelEl) {
      if (parts.secondary) {
        labelEl.replaceChildren(
          document.createTextNode(parts.primary),
          el('span', { className: 'stage-label-sub', text: parts.secondary })
        );
      } else {
        labelEl.textContent = parts.primary;
      }
    }
  });

  dom.speedDownBtn.title = t('topbar.speedDownTitle');
  dom.speedDownBtn.setAttribute('aria-label', t('topbar.speedDownAria'));
  dom.speedPill.title = t('topbar.speedPillTitle');
  dom.speedUpBtn.title = t('topbar.speedUpTitle');
  dom.speedUpBtn.setAttribute('aria-label', t('topbar.speedUpAria'));

  if (dom.localeToggle) {
    dom.localeToggle.title = t('topbar.localeToggleTitle');
    dom.localeToggle.setAttribute('aria-label', t('topbar.localeToggleAria'));
    dom.localeToggle.dataset.locale = locale;
    dom.localeToggle.querySelectorAll('.locale-opt').forEach((opt) => {
      opt.classList.toggle('is-active', opt.dataset.localeOpt === locale);
    });
  }

  dom.cmdTrigger.title = t('topbar.cmdTriggerTitle');
  dom.openNotes.title = t('notes.title');
  dom.openNotes.setAttribute('aria-label', t('notes.title'));
  dom.openNotes.querySelector('span').textContent = t('notes.title');

  if (dom.waveformStrip) {
    dom.waveformStrip.setAttribute('aria-label', t('waveform.stripAria'));
  }
  dom.playToggleBtn.title = t('waveform.playTitle');
  dom.prevSegBtn.title = t('waveform.prevSegTitle');
  dom.prevSegBtn.setAttribute('aria-label', t('waveform.prevSegAria'));
  dom.nextSegBtn.title = t('waveform.nextSegTitle');
  dom.nextSegBtn.setAttribute('aria-label', t('waveform.nextSegAria'));

  dom.paletteDialog.setAttribute('aria-label', t('palette.aria'));
  dom.paletteInput.setAttribute('aria-label', t('palette.aria'));
  dom.paletteList.setAttribute('aria-label', t('palette.aria'));
  dom.paletteInput.placeholder = t('palette.placeholder');

  syncTransportUi();
}

function captureEditableFocus() {
  const active = document.activeElement;
  if (!active || !active.dataset || !active.dataset.testid) return null;
  if (active.tagName !== 'INPUT' && active.tagName !== 'TEXTAREA' && active.tagName !== 'SELECT') {
    return null;
  }
  return {
    testid: active.dataset.testid,
    selectionStart: typeof active.selectionStart === 'number' ? active.selectionStart : null,
    selectionEnd: typeof active.selectionEnd === 'number' ? active.selectionEnd : null,
  };
}

function restoreEditableFocus(saved) {
  if (!saved) return;
  const next = document.querySelector(`[data-testid="${saved.testid}"]`);
  if (!next || typeof next.focus !== 'function') return;
  next.focus();
  if (
    saved.selectionStart !== null &&
    saved.selectionEnd !== null &&
    typeof next.setSelectionRange === 'function'
  ) {
    try {
      next.setSelectionRange(saved.selectionStart, saved.selectionEnd);
    } catch {
      // Ignore selection restore on inputs that do not support selection ranges
    }
  }
}

function handleLocaleToggle() {
  // Zero-loss hot-switch: NEVER stops Web Audio, NEVER wipes #dictation-input,
  // NEVER changes Spoiler Guard state, NEVER discards blindspot drafts or Stage 4 recordings.
  toggleLocale();
  hideTranslation();
  applyStaticI18n();
  updateShellHeaderAndTelemetry();

  if (state.stage === 1 && state.mountedStage === 1) {
    const saved = captureEditableFocus();
    renderStageContent();
    restoreEditableFocus(saved);
  } else if (state.stage === 2 && state.mountedStage === 2) {
    refreshStage2I18nInPlace();
  } else if (state.stage === 3 && state.mountedStage === 3) {
    const saved = captureEditableFocus();
    renderStage3Context();
    renderStage3Coach();
    renderStage3Blindspots();
    restoreEditableFocus(saved);
  } else if (state.stage === 4 && state.mountedStage === 4) {
    refreshStage4I18nInPlace();
  } else {
    renderStageContent();
  }

  if (state.palette.open) {
    renderPaletteList();
  }
  setStatus(t('status.localeSwitched'), 'info', 1800);
}

function syncTransportUi() {
  const waiting = Boolean(pendingClipOpen());
  const capturing = isCapturingAudio();
  dom.playToggleBtn.disabled = capturing || (waiting && !audio.wantsPlayback);
  dom.playToggleBtn.setAttribute('aria-label', audio.wantsPlayback ? t('waveform.pause') : t('waveform.play'));
  dom.playToggleBtn.classList.toggle('is-playing', audio.wantsPlayback);
  dom.prevSegBtn.disabled = dom.nextSegBtn.disabled = waiting;
  dom.waveformWrap.setAttribute('aria-disabled', String(waiting));
  for (const button of document.querySelectorAll('[data-testid="play-sentence"], #play-selection, #play-native-btn')) {
    button.disabled = waiting || capturing;
  }
  const record = document.getElementById('record-btn');
  if (record) {
    const rec = state.recording;
    record.disabled = rec.status === 'starting' || rec.status === 'analyzing' || (waiting && rec.status !== 'recording');
    document.getElementById('playback-self-btn').disabled = waiting || capturing || !rec.buffer;
    document.getElementById('chorusing-toggle').disabled = capturing || (waiting && !state.chorusing.enabled);
  }
  if (state.palette.open) syncPaletteTransport();
}

// Transcription follows the active source independently of the import panel.
// Closing that panel or changing stages must never stop the local worker.
let transcription = null;

function transcriptionLabel(clip) {
  const plan = clip?.transcription;
  if (!plan || !clip.duration_ms) return '';
  const done = plan.completed.reduce((sum, index) =>
    sum + Math.min(plan.batch_ms, clip.duration_ms - index * plan.batch_ms), 0);
  return t('transcription.done', { percent: Math.floor(100 * done / clip.duration_ms) });
}

function renderTranscription() {
  const button = document.getElementById('transcription');
  const clip = state.clip;
  button.hidden = !clip?.transcription || clip.transcript_complete;
  if (button.hidden) return;
  const paused = transcription?.paused;
  const position = pendingJump?.at;
  button.disabled = !paused;
  const action = paused ? t('transcription.resume')
    : position != null ? t('transcription.priority', { time: formatMs(position) }) : '';
  button.textContent = [transcriptionLabel(clip), action].filter(Boolean).join(' · ');
}

function updateTranscriptRow(clip, progress) {
  const row = state.clips.find(c => c.id === clip.id);
  if (row) Object.assign(row, {
    transcription: clip.transcription, segment_count: clip.segments.length, progress,
  });
}

function watchTranscript(job) {
  clearTimeout(transcription?.timer);
  transcription = null;
  if (state.clip?.transcription && !state.clip.transcript_complete) {
    transcription = { clip: state.clip, libraryKey: state.libraryKey, paused: false };
    void pollTranscript(transcription, job);
  }
}

async function resumeTranscript() {
  if (!transcription) return;
  clearTimeout(transcription.timer);
  transcription = { ...transcription, jobId: null, paused: false };
  renderTranscription();
  await pollTranscript(transcription);
}

async function pollTranscript(watch, job) {
  const { clip } = watch;
  const current = () => transcription === watch && state.clip === clip;
  if (!current()) return;
  try {
    if (!job) {
      job = watch.jobId
        ? await api.getYoutubeImportJob(watch.jobId)
        : await apiJson('/api/clips/' + enc(clip.id) + '/transcription', {
            method: 'POST', body: JSON.stringify({ library_key: watch.libraryKey, priority_ms: pendingJump?.at ?? null }),
          });
    }
    if (!current()) return;
    if (job.status !== 'running' || job.published_batches > clip.transcription.completed.length) {
      await refreshTranscript(watch);
      if (!current() || clip.transcript_complete) return;
    }
    if (job.status !== 'running') throw new Error(job.error);
    watch.jobId = job.job_id;
    watch.timer = setTimeout(() => pollTranscript(watch), YT_POLL_INTERVAL_MS);
  } catch {
    if (current()) {
      watch.paused = true;
      renderTranscription();
    }
  }
}

async function refreshTranscript(watch) {
  const { clip } = watch;
  while (state.progressWrite) await state.progressWrite;
  const previous = state.progress;
  const active = currentSegment();
  const data = await api.getClip(clip.id, active.id);
  if (transcription !== watch || state.clip !== clip) return;
  if (!data.library_key || data.library_key !== watch.libraryKey) throw new Error('Library changed');
  if (state.progressWrite || previous !== state.progress || active !== currentSegment()) return refreshTranscript(watch);

  // Keep the active object alive for playback, microphone and editing callbacks.
  const key = previous?.keys[state.segmentIdx];
  const index = key && data.progress ? data.progress.keys.indexOf(key)
    : data.clip.segments.findIndex(s => s.id === active.id);
  if (index < 0 || data.clip.segments[index].text !== active.text) throw new Error();
  // A new batch can extend the sentence beyond either immediate neighbor.
  const context = currentLesson()?.context;
  const contextChanged = state.coach.key && (!context || !data.context ||
    ['sentence', 'start_ms', 'end_ms', 'previous', 'next'].some(k => context[k] !== data.context[k]));
  const headingChanged = index !== state.segmentIdx || clip.transcript_complete !== data.clip.transcript_complete;
  data.clip.segments[index] = Object.assign(active, data.clip.segments[index]);
  Object.assign(clip, data.clip);
  state.segmentIdx = index;
  state.progress = clipProgress(data);
  updateTranscriptRow(clip, data.progress);
  if (contextChanged) onTranscriptContextChanged();
  onTranscriptUpdated();
  updateShellHeaderAndTelemetry();
  if (state.stage === 1) {
    const saved = captureEditableFocus();
    const scroll = dom.stageViewport.scrollTop;
    const list = document.querySelector('.seg-preview-list')?.scrollTop;
    renderStageContent();
    restoreEditableFocus(saved);
    dom.stageViewport.scrollTop = scroll;
    if (list) document.querySelector('.seg-preview-list')?.scrollTo(0, list);
  } else if (state.stage === 3 && !contextChanged) {
    if (headingChanged) renderStage3Context();
    onlineCoach.prepare(false, true);
  }
  if (clip.transcript_complete) setStatus(t('transcription.finished'), 'ok');
}

// While the next clip opens, the old transcript and the slice form still
// belong to the previous clip. Keep the library and Start button reachable.
function syncClipEditors() {
  const panel = dom.stageViewport.querySelector('[data-clip-editor]');
  if (panel) panel.inert = Boolean(state.selection?.loading && !state.selection.fromImport);
  const submit = panel?.querySelector('[data-testid="slice-submit-btn"]');
  if (submit) submit.disabled = Boolean(pendingClipOpen()) || submit.hasAttribute('data-transcribing');
}

function renderProgress() {
  renderTranscription();
  syncClipEditors();
  syncTransportUi();
  const opening = pendingClipOpen();
  const editor = document.getElementById('dictation-input');
  if (editor) editor.readOnly = Boolean(opening);
  const start = document.querySelector('[data-testid="start-blind-btn"]');
  if (start) {
    const busy = opening?.requested?.autoPlay;
    start.setAttribute('aria-busy', String(Boolean(busy)));
    start.textContent = t(busy ? 'topbar.loadingClips' : 'stage1.startBlindBtn');
  }
  const { progress, stage, segmentIdx } = state;
  dom.progress.hidden = !stageNames[stage] || !currentSegment();
  if (dom.progress.hidden) return;
  const key = progress?.keys[segmentIdx];
  dom.completionLabel.textContent = t('progress.complete');
  dom.completion.disabled = !key || Boolean(state.progressWrite || opening);
  dom.completion.checked = Boolean(progress?.marks[key]?.includes(stageNames[stage]));
  dom.stageCount.textContent = key ? formatProgress(progress, stage) : t('progress.unavailable');
}

async function changeProgress() {
  const { clip, progress, segmentIdx, stage } = state;
  if (state.progressWrite || pendingClipOpen() || !clip || !progress) return renderProgress();
  const change = {
    library_key: progress.library_key,
    key: progress.keys[segmentIdx],
    stage: stageNames[stage],
    complete: dom.completion.checked,
  };
  dom.completion.disabled = true;
  state.progressWrite = api.setProgress(clip.id, change).then(saved => {
    if (state.clip !== clip) return;
    // A preceding segment may have arrived while this transcript was open.
    state.progress = { ...saved, keys: progress.keys, library_key: progress.library_key };
    const meta = state.clips.find(c => c.id === clip.id);
    if (meta) meta.progress = saved;
    state.progressDirty = saved;
  }).catch(() => setStatus(t('progress.failed'), 'error'));
  await state.progressWrite;
  state.progressWrite = null;
  renderProgress();
}

// A shared segment may have changed other clips' counts. Refresh just those
// labels on returning to the library, leaving in-flight list edits alone.
async function refreshProgressList() {
  if (state.progressWrite) await state.progressWrite;
  const dirty = state.progressDirty;
  if (!dirty) return;
  try {
    const data = await apiJson('/api/clips');
    if (state.progressDirty !== dirty || state.libraryKey !== data.library_key) return;
    state.progressDirty = null;
    const summaries = new Map(data.clips.map(c => [c.id, c.progress]));
    for (const meta of state.clips) {
      if (!summaries.has(meta.id)) continue;
      meta.progress = summaries.get(meta.id);
      const label = document.querySelector(`[data-testid="clip-item-${CSS.escape(meta.id)}"] .clip-progress`);
      if (label) label.textContent = formatClipProgress(meta.progress);
    }
  } catch {
    if (state.stage === 1) setStatus(t('stage1.trashRefreshFailed'), 'error');
  }
}

function updateShellHeaderAndTelemetry() {
  renderProgress();
  const clip = state.clip;
  const segs = clip?.segments || [];
  const { first, last } = rangeBounds(segs, state.practiceRange);
  const total = last - first + 1;
  const segNum = total > 0 ? state.segmentIdx - first + 1 : 0;

  if (clip) {
    const prefix = state.practiceRange ? rangeLabel(state.practiceRange) + ' · ' : '';
    dom.topbarClipTitle.textContent = prefix + state.session.title(clip);
  } else if (state.clipLoadState === 'loading') {
    dom.topbarClipTitle.textContent = t('topbar.loadingClips');
  } else if (state.clipLoadState === 'empty') {
    dom.topbarClipTitle.textContent = t('topbar.noClipsFound');
  } else if (state.clipLoadState === 'offline') {
    dom.topbarClipTitle.textContent = t('topbar.backendOffline');
  } else {
    dom.topbarClipTitle.textContent = t('topbar.noClipSelected');
  }

  dom.topbarSegCounter.textContent =
    total > 0 ? `${String(segNum).padStart(2, '0')}/${String(total).padStart(2, '0')}` : '--/--';

  dom.stageTabs.forEach((btn) => {
    const active = Number(btn.dataset.stage) === state.stage;
    btn.classList.toggle('is-active', active);
    btn.setAttribute('aria-pressed', String(active));
  });

  dom.speedPill.textContent = `${state.speed.toFixed(1)}x`;

  // Position and speed are already visible in the player.
  const modeTag =
    state.stage === 2
      ? state.spoiler.mode === 'unlocked'
        ? t('telemetry.mode.unlocked')
        : state.spoiler.mode === 'peeking'
          ? t('telemetry.mode.peek', { level: state.spoiler.level })
          : t('telemetry.mode.blind')
      : state.stage === 4 && state.recording.status === 'recording'
        ? t('telemetry.mode.rec')
        : state.stage === 4 && state.chorusing.enabled
          ? t('telemetry.mode.chorusing')
          : getStageShortMode(state.stage);

  dom.telemetryLeft.textContent = modeTag;

  // Context-aware footer keycaps (keycaps never translated)
  const hintsByStage = {
    1: [
      ['Enter', t('telemetry.hint.startBlind')],
      ['↑/↓', t('telemetry.hint.select')],
      ['Ctrl+K', t('telemetry.hint.commands')],
    ],
    2: [
      ['Alt+[', t('telemetry.hint.rewind')],
      ['Alt+←/→', t('telemetry.hint.seg')],
      ['Ctrl+K', t('telemetry.hint.commands')],
    ],
    3: [
      ['Tab', t('telemetry.hint.replay')],
      ['Alt+[', t('telemetry.hint.rewind')],
      ['Alt+←/→', t('telemetry.hint.seg')],
      ['Ctrl+4', t('telemetry.hint.recite')],
    ],
    4: [
      ['Tab', t('telemetry.hint.native')],
      ['Alt+R', t('telemetry.hint.record')],
      ['Alt+M', t('telemetry.hint.yours')],
      ['Alt+C', t('telemetry.hint.chorus')],
      ['Alt+0-3', t('telemetry.hint.cues')],
    ],
  };

  dom.telemetryHints.replaceChildren(
    ...(hintsByStage[state.stage] || []).map(([k, lbl]) =>
      el('span', { className: 'hint-pair' }, [el('kbd', { text: k }), el('span', { text: lbl })])
    )
  );
}

// ============================================================================
// Rendering: Stage Views (Mount Only Active Stage -> Zero Leakage!)
// ============================================================================
function renderAll() {
  updateShellHeaderAndTelemetry();
  renderStageContent();
}

// Practice only shows a translation on request. A detached or hidden reveal
// must not start generation after its cache lookup, or repaint a later one.
function mountTranslation() {
  const toolbar = document.querySelector('.blind-header .blind-controls, .recite-toolbar');
  if (!toolbar || !currentSegment()) return;
  const output = el('div', {
    className: 'note-translation', dataset: { testid: 'practice-translation' },
    hidden: true, role: 'status',
  });
  const toggle = el('button', {
    type: 'button', className: 'pill', id: 'translation-toggle',
    dataset: { testid: 'translation-toggle' }, onClick: reveal,
    onMousedown: event => event.preventDefault(),
    title: t('questions.show'), text: t('questions.show'), 'aria-expanded': 'false',
  });
  toolbar.append(toggle);
  toolbar.closest('.blind-header, .recite-toolbar').after(output);

  let active;
  let timer;
  toggle.hideTranslation = () => {
    clearTimeout(timer);
    active = null;
    output.hidden = true;
    output.textContent = '';
    toggle.setAttribute('aria-expanded', 'false');
    toggle.textContent = toggle.title = t('questions.show');
  };

  async function reveal() {
    if (active) return toggle.hideTranslation();
    const request = {};
    active = request;
    const clipId = state.activeClipId;
    const seg = currentSegment();
    const current = () => toggle.isConnected && active === request && segKey(clipId, seg) === segKey();
    toggle.setAttribute('aria-expanded', 'true');
    toggle.textContent = toggle.title = t('questions.hide');
    output.hidden = false;
    output.textContent = t('questions.loading');
    try {
      const data = await api.getSegmentCoach(clipId, seg.id);
      if (!current()) return;
      let translation = data.translation || seg.translation;
      if (!translation && data.coach_enabled && !data.ai_ready) {
        const result = await apiJson(`/api/clips/${enc(clipId)}/segments/${enc(seg.id)}/coach`, {
          method: 'POST', body: '{}',
        });
        translation = result.translation;
      }
      if (current()) output.textContent = translation || t(data.coach_enabled ? 'questions.retry' : 'questions.unavailable');
    } catch {
      if (current()) output.textContent = t('questions.retry');
    } finally {
      if (current()) timer = setTimeout(toggle.hideTranslation, 10000);
    }
  }
}

function hideTranslation() {
  document.getElementById('translation-toggle')?.hideTranslation();
}

function renderStageContent() {
  hideTranslation();
  const prevChaptersScroll =
    state.stage === 1
      ? document.querySelector('[data-testid="yt-chapters-list"]')?.scrollTop ?? null
      : null;

  state.mountedStage = state.stage;
  dom.stageViewport.replaceChildren();

  if (state.stage === 1) renderStage1();
  else if (state.stage === 2) renderStage2();
  else if (state.stage === 3) renderStage3();
  else if (state.stage === 4) renderStage4();
  syncClipEditors();
  if (state.stage === 2 || state.stage === 4) mountTranslation();

  if (prevChaptersScroll !== null) {
    const nextChapters = document.querySelector('[data-testid="yt-chapters-list"]');
    if (nextChapters) nextChapters.scrollTop = prevChaptersScroll;
  }
}

// --- Stage 1: Select Clip ---
function isYtImportRunning() {
  return state.ytImport.job?.status === 'running';
}

function openCoachSettings({ onReady } = {}) {
  audio.stopAll();
  showCoachSettings(dom.settings, {
    el, apiJson,
    onSave: () => {
      onlineCoach.reset();
      onTranscriptContextChanged();
      if (onReady) state.coach.ready?.then(onReady);
    },
  });
}

function openSettings() {
  hideTranslation();
  audio.stopAll();
  showStorage(dom.settings, {
    el, apiJson, openCoachSettings,
    openTrash: () => {
      state.trash = null;
      toggleTrash();
    },
  });
}

async function toggleTrash() {
  if (state.trashBusy) return;
  state.trashBusy = true;
  try {
    state.trash = state.trash ? null : await api.listTrash();
  } catch {
    setStatus(t('stage1.trashRefreshFailed'), 'error');
  } finally {
    state.trashBusy = false;
    if (state.stage === 1) renderStageContent();
  }
}

function trashActionDisabled() {
  return state.trashBusy || isYtImportRunning() || state.ytImport.submitting;
}

async function removeFromLibrary(ids) {
  state.clips = state.clips.filter(c => !ids.has(c.id));
  state.clipLoadState = state.clips.length ? 'ready' : 'empty';
  if (ids.has(state.selection?.clipId)) state.selection = null;
  if (ids.has(state.activeClipId)) {
    stopChorusing();
    audio.stopAll(true);
    resetRecordingForSegment();
    releasePeek(true);
    state.activeClipId = null;
    pendingJump = null;
    state.practiceRange = null;
    state.clip = null;
    watchTranscript();
    state.clipWaveformPeaks = [];
    state.segmentWaveform = null;
    state.blindspots = [];
    state.blindspotsMarkdown = '';
    state.showRawMarkdown = false;
    resetGrade();
    state.clozeHint = null;
    state.coach = { key: null, data: null, loading: false, error: null };
    state.cues = { key: null, data: null, loading: false, error: null };
    state.stage = 1;
    // An automatic fallback must not overwrite another window's newer position.
    const fallback = state.clips.find(matchesLibrary) || state.clips[0];
    if (fallback && !state.selection?.loading) await selectClip(fallback.id, { remember: false });
  }
}

async function changeTrash(id, trashed) {
  if (trashActionDisabled()) return;
  const selection = state.selection;
  state.trashBusy = true;
  let committed = false;
  try {
    const result = await api.setTrashed(id, trashed);
    if (result?.trashed !== trashed) throw new Error('Unexpected trash response');
    committed = true;
    if (trashed) {
      await removeFromLibrary(new Set([id]));
    } else {
      state.trash = state.trash.filter(c => c.id !== id);
      // A detail load or progress write can update a row while the index is in flight.
      const before = new Map(state.clips.map(row => [
        row.id, { row, progress: row.progress, transcription: row.transcription },
      ]));
      const list = await api.listClips();
      if (!list.clips?.some(c => c.id === id)) throw new Error('Clip unavailable');
      for (const item of list.clips) {
        const saved = before.get(item.id);
        if (!saved) continue;
        const { row, progress, transcription } = saved;
        if (row.progress !== progress) item.progress = row.progress;
        if (row.transcription !== transcription) {
          item.transcription = row.transcription;
          item.segment_count = row.segment_count;
        }
      }
      state.clips = list.clips;
      state.clipLoadState = 'ready';
      if (state.stage === 1 && state.selection === selection) {
        await selectClip(id);
        // Preserve the open error or the user's newer selection.
        if (state.activeClipId !== id) return;
      }
    }
    if (trashed && state.trash) state.trash = await api.listTrash();
    setStatus(t(trashed ? 'stage1.moved' : 'stage1.restored'), 'ok');
  } catch {
    if (committed) state.trash = null;
    const message = committed ? 'stage1.trashRefreshFailed' : trashed ? 'stage1.trashFailed' : 'stage1.restoreFailed';
    setStatus(t(message), 'error', 6000);
  } finally {
    state.trashBusy = false;
    if (state.stage === 1) renderAll();
  }
}

function trashAction(clip, trashed) {
  const label = t(trashed ? 'stage1.move' : 'stage1.restore');
  return el('button', {
    type: 'button', className: 'btn btn-ghost',
    text: label, 'aria-label': label + ' · ' + state.session.title(clip),
    dataset: { testid: (trashed ? 'trash-' : 'restore-') + clip.id },
    disabled: trashActionDisabled(),
    onClick: () => changeTrash(clip.id, trashed),
  });
}

async function emptyTrash(snapshot) {
  if (trashActionDisabled() || state.trash !== snapshot) return;
  const session = state.session;
  state.trashBusy = true;
  renderStageContent();
  try {
    const items = snapshot.map(({ id, token }) => ({ id, token }));
    const expected = new Set(items.map(item => item.id));
    session.flushDrafts();
    const before = session.snapshotClips(expected);
    const { ok, deleted } = await api.emptyTrash(items);
    if (!Array.isArray(deleted) || !deleted.every(id => expected.has(id))) {
      throw new Error('Unexpected trash response');
    }
    const ids = new Set(deleted);
    if (ids.size !== deleted.length || (ok && ids.size !== expected.size)) {
      throw new Error('Unexpected trash response');
    }
    session.forgetClips(ids, before);
    if (session !== state.session) return;
    // Re-importing the same clip ID must not reuse old segment data.
    for (const cache of [state.hintCache, audio.cache]) {
      for (const key of cache.keys()) {
        if (ids.has(key.split(':', 1)[0])) cache.delete(key);
      }
    }
    // Another window may have moved the current clip to Trash. On a partial
    // failure the remaining items still belong in Trash, not the library.
    await removeFromLibrary(expected);
    if (!ok) throw new Error('Incomplete trash deletion');
    state.trash = [];
    setStatus(t('stage1.trashEmpty'), 'ok');
  } catch {
    // Another window may have changed the list. Require a fresh confirmation.
    state.trash = await api.listTrash().catch(() => null);
    setStatus(t(state.trash ? 'stage1.emptyTrashFailed' : 'stage1.trashRefreshFailed'), 'error', 6000);
  } finally {
    if (session !== state.session) {
      state.trash = null;
      setStatus(t('stage1.trashRefreshFailed'), 'error', 6000);
    }
    state.trashBusy = false;
    if (state.stage === 1) renderAll();
  }
}

function renderTrash() {
  const panel = el('div', { className: 'clip-list', dataset: { testid: 'trash-list' } });
  const bytes = state.trash.reduce((sum, c) => sum + c.bytes, 0);
  if (!state.trash.length) {
    panel.appendChild(el('div', { className: 'trash-summary muted-note', text: t('stage1.trashEmpty') }));
    return panel;
  }
  const snapshot = state.trash;
  const empty = el('button', {
    type: 'button', className: 'btn btn-ghost', text: t('stage1.emptyTrash'),
    dataset: { testid: 'empty-trash' }, disabled: trashActionDisabled(),
    onClick: () => showPrompt(true),
  });
  const cancel = el('button', {
    type: 'button', className: 'btn', text: t('notes.cancel'),
    dataset: { testid: 'cancel-empty-trash' }, onClick: () => showPrompt(false),
  });
  const confirm = el('button', {
    type: 'button', className: 'btn btn-danger-active', text: t('stage1.deletePermanently'),
    dataset: { testid: 'confirm-empty-trash' },
    onClick: () => {
      if (prompt.isConnected && !prompt.hidden) emptyTrash(snapshot);
    },
  });
  const prompt = el('div', { className: 'section-head', hidden: true }, [
    t('stage1.confirmEmptyTrash', { count: snapshot.length }),
    el('div', { className: 'section-head-actions' }, [cancel, confirm]),
  ]);
  function showPrompt(show) {
    // Keep the confirmation away from a second click on the original button.
    empty.disabled = show;
    prompt.hidden = !show;
    (show ? cancel : empty).focus();
  }
  panel.appendChild(el('div', { className: 'trash-summary muted-note' }, [
    el('div', { className: 'section-head' }, [
      t('stage1.trashSize', { mb: (bytes / 1048576).toFixed(2) }), empty,
    ]),
    prompt,
  ]));
  for (const clip of state.trash) {
    panel.appendChild(el('div', { className: 'trash-item' }, [
      el('span', { className: 'clip-row-title', text: state.session.title(clip) }),
      trashAction(clip, false),
    ]));
  }
  return panel;
}

function matchesLibrary(clip) {
  if (state.favoritesOnly && !state.session.isFavorite(clip.id)) return false;
  const query = state.librarySearch.trim().toLowerCase();
  if (!query) return true;
  const yt = clip.youtube;
  return [state.session.title(clip), clip.title, clip.source, clip.id, yt?.title, yt?.channel, yt?.url]
    .some(field => field?.toLowerCase().includes(query));
}

function lastStudyLabel(study) {
  if (!study) return t('library.new');
  const parts = [getStageShortMode(study.stage)];
  if (study.range) parts.push(rangeLabel(study.range));
  if (Number.isFinite(study.startMs)) parts.push(formatMs(study.startMs));
  const date = new Date(study.at);
  if (Number.isFinite(date.getTime())) {
    const time = date.toLocaleString(getLocale(), { dateStyle: 'medium', timeStyle: 'short' });
    parts.push(t('library.last', { time }));
  }
  return parts.join(' · ');
}

function libraryDetails(clip) {
  const input = el('input', {
    className: 'field-input', value: state.session.title(clip),
    'aria-label': t('library.title'), maxLength: 120, required: true, pattern: '.*\\S.*',
    dataset: { testid: 'title-' + clip.id },
  });
  const form = el('form', {
    className: 'library-rename',
    onSubmit: e => {
      e.preventDefault();
      state.session.rename(clip, input.value.trim());
      if (!matchesLibrary(clip)) state.librarySearch = '';
      renderAll();
      document.getElementById('details-' + clip.id)?.focus();
    },
  }, [
    input,
    el('button', { type: 'submit', className: 'btn', text: t('library.rename') }),
  ]);
  const yt = clip.youtube;
  return el('div', { className: 'library-details', id: 'info-' + clip.id }, [
    el('span', { text: t('library.original', { title: yt?.title || clip.title || clip.id }) }),
    el('span', { text: yt?.url || clip.source || t('stage1.defaultSource') }),
    el('div', { className: 'clip-row-stats' }, [
      clip.kind ? el('span', { className: 'clip-kind-tag', text: translateClipKind(clip.kind) }) : null,
      el('span', { text: t('stage1.segCount', { count: clip.segment_count ?? 0 }) }),
      el('span', { text: t('stage1.spotCount', { count: clip.blindspot_count ?? 0 }) }),
    ]),
    form,
  ]);
}

function libraryEntry(clip) {
  const { id, youtube } = clip;
  const title = state.session.title(clip);
  const selected = id === state.activeClipId;
  const study = state.session.lastStudy(id);
  const source = youtube?.channel || clip.source || t('stage1.defaultSource');
  // Only use the embedded image. Even a valid remote URL would leak a library visit.
  const data = youtube?.thumbnail_data;
  const thumbnail = /^data:image\/(jpeg|png|webp);base64,/i.test(data)
    ? el('img', { src: data, alt: '', loading: 'lazy', onError: e => e.target.remove() })
    : null;
  const select = el('button', {
    type: 'button', className: `clip-row${selected ? ' is-selected' : ''}`,
    'aria-current': String(selected),
    dataset: { testid: 'clip-item-' + id, clipId: id },
    onClick: () => selectClip(id),
    onDblclick: () => selectClip(id, { autoStage: 2, autoPlay: true }),
  }, [
    thumbnail,
    el('span', { className: 'clip-row-main' }, [
      el('span', { className: 'clip-row-title', text: title, title }),
      el('span', { className: 'clip-row-source', text: source + ' · ' + formatDurationShort(clip.duration_ms) }),
      el('span', { className: 'muted-note', text: lastStudyLabel(study) }),
      clip.transcription ? el('span', { className: 'muted-note', text: transcriptionLabel(clip) }) : null,
      el('span', { className: 'clip-progress', text: formatClipProgress(clip.progress) }),
    ]),
  ]);
  const star = el('button', {
    type: 'button', className: 'icon-mini library-star', dataset: { testid: 'favorite-' + id },
    onClick: () => {
      const favorite = !state.session.isFavorite(id);
      state.session.setFavorite(id, favorite);
      if (!favorite && state.favoritesOnly) {
        renderStageContent();
        document.getElementById('favorites-only').focus();
      } else {
        showFavorite(favorite);
      }
    },
  });
  function showFavorite(favorite) {
    star.title = t(favorite ? 'library.unfavorite' : 'library.favorite');
    star.setAttribute('aria-label', star.title + ' · ' + title);
    star.setAttribute('aria-pressed', String(favorite));
    star.textContent = favorite ? '★' : '☆';
  }
  showFavorite(state.session.isFavorite(id));

  const actions = el('div', { className: 'section-head-actions' }, [
    star,
    el('button', {
      type: 'button', className: 'btn', text: t(study ? 'library.resume' : 'library.start'),
      dataset: { testid: 'resume-' + id },
      onClick: () => selectClip(id, { practice: true, autoStage: 2 }),
    }),
    el('button', {
      type: 'button', className: 'btn btn-ghost', id: 'details-' + id,
      text: t('library.details'), 'aria-expanded': 'false',
      onClick: e => {
        const details = row.querySelector('.library-details');
        if (details) details.remove();
        else row.appendChild(libraryDetails(clip));
        e.currentTarget.setAttribute('aria-expanded', String(!details));
      },
    }),
    trashAction(clip, true),
  ]);
  const row = el('div', { className: 'clip-entry' }, [select, actions]);
  return row;
}

function renderLibrary(root) {
  const list = el('div', { className: 'clip-list', dataset: { testid: 'clip-list' } });
  if (state.clips.length) {
    const search = el('input', {
      type: 'search', className: 'field-input', value: state.librarySearch,
      placeholder: t('library.search'), 'aria-label': t('library.search'),
      dataset: { testid: 'library-search' },
      onInput: e => {
        state.librarySearch = e.target.value;
        refresh();
      },
    });
    const favorites = el('button', {
      type: 'button', id: 'favorites-only', text: t('library.favorites'),
      onClick: () => {
        state.favoritesOnly = !state.favoritesOnly;
        refresh();
      },
    });
    root.appendChild(el('div', { className: 'library-filters' }, [search, favorites]));
    function refresh() {
      favorites.className = 'pill' + (state.favoritesOnly ? ' is-accent' : '');
      favorites.setAttribute('aria-pressed', String(state.favoritesOnly));
      const visible = state.clips.filter(matchesLibrary);
      list.replaceChildren(...visible.map(libraryEntry));
      if (!visible.length) {
        list.appendChild(el('div', { className: 'palette-empty', role: 'status', text: t('library.noMatch') }));
      }
      const showPreview = visible.some(c => c.id === state.activeClipId);
      root.querySelector('[data-testid="start-blind-btn"]').disabled = !showPreview;
      const detail = root.querySelector('.stage1-detail');
      if (detail) detail.hidden = !showPreview;
    }
    refresh();
  } else {
    if (state.unreadableClips.length) return;
    list.appendChild(el('div', { className: 'palette-empty mono', text: t('stage1.noClips') }));
  }
  root.appendChild(list);
}

function renderStage1() {
  const root = el('section', {
    className: 'stage-container',
    dataset: { testid: 'stage-view-1' },
  });

  const showImportPanel = state.ytImport.open || isYtImportRunning();

  const head = el('div', { className: 'section-head' }, [
    el('h2', { className: 'section-title', text: t('stage1.clipsHeading', { count: state.clips.length }) }),
    el('div', { className: 'section-head-actions' }, [
      el('button', {
        type: 'button', className: 'btn btn-ghost',
        text: t('storage.settings'), onClick: openSettings,
        'aria-haspopup': 'dialog', dataset: { testid: 'open-settings' },
      }),
      el('button', {
        type: 'button', className: 'btn btn-ghost',
        text: t('stage1.trash'), onClick: toggleTrash,
        'aria-expanded': String(Boolean(state.trash)),
        dataset: { testid: 'toggle-trash' },
      }),
      el('button', {
        type: 'button',
        className: `btn${showImportPanel ? ' is-active' : ''}`,
        dataset: { testid: 'toggle-import-btn' },
        'aria-expanded': String(showImportPanel),
        onClick: () => toggleYoutubeImportPanel(),
        text: t('stage1.importYoutubeBtn'),
      }),
      el('button', {
        type: 'button',
        className: 'btn btn-primary',
        dataset: { testid: 'start-blind-btn' },
        disabled: !state.clip,
        onClick: () => startBlindOnActiveClip(),
        text: t('stage1.startBlindBtn'),
      }),
    ]),
  ]);

  root.appendChild(head);
  if (state.trash) root.appendChild(renderTrash());
  if (showImportPanel) root.appendChild(buildYoutubeImportPanel());
  if (state.unreadableClips.length) {
    root.appendChild(el('div', {
      className: 'muted-note', role: 'status',
      dataset: { testid: 'unreadable-clips' },
      text: t('stage1.unreadable', { ids: state.unreadableClips.join(', ') }),
    }));
  }
  renderLibrary(root);

  // Active Clip Detail: Segment timeline preview + Sub-Clip Slicer
  if (state.clip) {
    const segs = state.clip.segments || [];
    const detail = el('div', {
      className: 'stage1-detail', hidden: !matchesLibrary(state.clip), dataset: { clipEditor: '' },
    });

    // Segment list panel (defaults to blind timestamps so Stage 1 never leaks Stage 2!)
    const segPanel = el('div', { className: 'panel' });
    segPanel.appendChild(
      el('div', { className: 'section-head' }, [
        el('h3', { className: 'section-title', text: t('stage1.segmentsHeading', { count: segs.length }) }),
        el('button', {
          type: 'button',
          className: 'pill',
          onClick: () => {
            state.stage1RevealText = !state.stage1RevealText;
            renderStageContent();
          },
          text: state.stage1RevealText ? t('stage1.hidePreview') : t('stage1.previewText'),
        }),
      ])
    );

    const segList = el('div', {
      className: 'seg-preview-list',
      dataset: { testid: 'clip-segments-list' },
    });

    const sliceStart = segs.findIndex(s => s.id === state.sliceStartId);
    const sliceEnd = segs.findIndex(s => s.id === state.sliceEndId);
    const { first, last } = rangeBounds(segs, state.practiceRange);
    segs.forEach((s, idx) => {
      const inSlice = state.practiceRange && !state.previewSlice ? idx >= first && idx <= last : idx >= sliceStart && idx <= sliceEnd;
      const durSec = Math.max(0, (s.original_end_ms - s.original_start_ms) / 1000).toFixed(1);
      segList.appendChild(
        el(
          'button',
          {
            type: 'button',
            className: `seg-preview-item${inSlice ? ' in-slice' : ''}${idx === state.segmentIdx ? ' is-active' : ''}`,
            'aria-current': String(idx === state.segmentIdx),
            onClick: () => {
              if (idx < first || idx > last) state.practiceRange = null;
              state.previewSlice = false;
              state.rangeEdit = null;
              goToSegment(idx, { force: true });
            },
          },
          [
            el('span', { className: 'seg-preview-id mono', text: `#${String(idx + 1).padStart(2, '0')}` }),
            el('span', {
              className: 'seg-preview-snippet',
              text: state.stage1RevealText
                ? s.text || ''
                : `${formatMs(s.original_start_ms)} – ${formatMs(s.original_end_ms)}`,
            }),
            el('span', { className: 'mono', text: `${durSec}s` }),
          ]
        )
      );
    });
    segPanel.appendChild(segList);

    // Sub-clip slicer panel
    const slicePanel = el('div', { className: 'panel' });
    slicePanel.appendChild(rangeForm(state.clip));
    slicePanel.appendChild(el('h3', { className: 'section-title', text: t('stage1.sliceHeading') }));

    function updateSlicePreview() {
      keepEditingClip();
      state.previewSlice = true;
      // Both selects are rebuilt. Keep the next arrow key in the same field.
      const focus = captureEditableFocus();
      renderStageContent();
      restoreEditableFocus(focus);
    }

    const startSelect = el(
      'select',
      {
        className: 'field-select mono',
        dataset: { testid: 'slice-start-select' },
        onChange: (e) => {
          state.sliceStartId = Number(e.target.value);
          if (sliceEnd < e.target.selectedIndex) state.sliceEndId = state.sliceStartId;
          updateSlicePreview();
        },
      },
      segs.map((s, idx) =>
        el('option', {
          value: s.id,
          selected: s.id === state.sliceStartId,
          text: `#${String(idx + 1).padStart(2, '0')} (${formatMs(s.original_start_ms)})`,
        })
      )
    );

    const endSelect = el(
      'select',
      {
        className: 'field-select mono',
        dataset: { testid: 'slice-end-select' },
        onChange: (e) => {
          state.sliceEndId = Number(e.target.value);
          if (sliceStart > e.target.selectedIndex) state.sliceStartId = state.sliceEndId;
          updateSlicePreview();
        },
      },
      segs.map((s, idx) =>
        el('option', {
          value: s.id,
          selected: s.id === state.sliceEndId,
          text: `#${String(idx + 1).padStart(2, '0')} (${formatMs(s.original_end_ms)})`,
        })
      )
    );

    const titleInput = el('input', {
      type: 'text',
      className: 'field-input',
      dataset: { testid: 'slice-title-input' },
      placeholder: t('stage1.sliceTitlePlaceholder', { title: state.session.title(state.clip) }),
      value: state.sliceTitle,
      onInput: (e) => {
        keepEditingClip();
        state.sliceTitle = e.target.value;
      },
    });

    const pending = !state.clip.transcript_complete && (sliceStart < 0 || sliceEnd < 0 ||
      !state.clip.transcription?.batch_ms ||
      transcriptionGap(state.clip, segs[sliceStart].original_start_ms, segs[sliceEnd].original_end_ms) !== null);
    const sliceForm = el(
      'form',
      {
        className: 'slice-form',
        dataset: { testid: 'slice-form' },
        onSubmit: async (e) => {
          e.preventDefault();
          await handleCreateSlice();
        },
      },
      [
        el('div', { className: 'field-row' }, [
          el('label', { className: 'field-label' }, [t('stage1.sliceStart'), startSelect]),
          el('label', { className: 'field-label' }, [t('stage1.sliceEnd'), endSelect]),
        ]),
        el('label', { className: 'field-label' }, [t('stage1.sliceTitleLabel'), titleInput]),
        el('button', {
          type: 'submit',
          className: 'btn',
          dataset: { testid: 'slice-submit-btn', transcribing: pending ? '' : null },
          disabled: pending,
          text: t(pending ? 'stage1.slicePending' : 'stage1.sliceSubmit'),
        }),
      ]
    );

    slicePanel.appendChild(sliceForm);
    detail.append(segPanel, slicePanel);
    root.appendChild(detail);
  }

  dom.stageViewport.appendChild(root);
}

// Opening an uncached waveform can take longer than the next click. Keep the
// intent on this request so a failure or a new selection cannot inherit it.
function queueStageForSelection(stage, autoPlay = false) {
  const opening = pendingClipOpen();
  if (!opening) return false;
  if (opening.requested?.stage !== stage || autoPlay) opening.requested = { stage, autoPlay };
  renderProgress();
  return true;
}

async function startBlindOnActiveClip() {
  if (queueStageForSelection(2, true)) return;
  const seg = currentSegment();
  if (!seg) return;
  await setStage(2);
  if (state.stage === 2 && seg === currentSegment()) audio.replay();
}

async function handleCreateSlice() {
  if (pendingClipOpen() || !state.clip || state.sliceStartId === null || state.sliceEndId === null) return;
  const { sliceStartId: startId, sliceEndId: endId } = state;
  const number = id => state.clip.segments.findIndex(s => s.id === id) + 1;
  const title = state.sliceTitle.trim() || `${state.session.title(state.clip)} (#${number(startId)}-#${number(endId)})`;
  const slugBase = String(state.clip.id || 'clip')
    .toLowerCase()
    .replace(/[^a-z0-9-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 64);
  const slug = `${slugBase || 'clip'}-s${startId}-${endId}-${Date.now().toString(36).slice(-4)}`;

  try {
    const res = await api.sliceClip(state.clip.id, {
      new_id: slug,
      title,
      start_segment_id: startId,
      end_segment_id: endId,
    });
    const listData = await api.listClips();
    state.clips = Array.isArray(listData.clips) ? listData.clips : state.clips;
    const createdId = res.clip?.id || slug;
    setStatus(t('status.sliceCreated', { title }), 'ok');
    await selectClip(createdId, { autoStage: 1 });
  } catch (err) {
    setStatus(t('status.sliceFailed', { error: err.message }), 'error');
  }
}

// --- Stage 1: Minimalist YouTube Clip Import Panel ---
function buildYoutubeImportPanel() {
  const yt = state.ytImport;
  const running = isYtImportRunning();
  const busy = yt.probing || yt.submitting || running;

  const panel = el('div', {
    className: 'panel import-panel',
    dataset: { testid: 'youtube-import-panel' },
  });

  // Compact panel header
  panel.appendChild(
    el('div', { className: 'import-panel-head' }, [
      el('div', { className: 'import-panel-head-left' }, [
        el('h3', { className: 'section-title', text: t('stage1.ytPanelTitle') }),
        el('span', { className: 'pill', text: t('stage1.ytFullHint') }),
      ]),
      !running
        ? el('button', {
            type: 'button',
            className: 'icon-mini import-close-btn mono',
            dataset: { testid: 'yt-import-close-btn' },
            title: t('stage1.ytCloseTitle'),
            'aria-label': t('stage1.ytCloseTitle'),
            onClick: () => closeYoutubeImportPanel(),
            text: '×',
          })
        : null,
    ])
  );

  // Row 1: URL Probe Form
  const urlInput = el('input', {
    type: 'text',
    inputmode: 'url',
    className: 'field-input mono import-url-input',
    dataset: { testid: 'yt-url-input' },
    placeholder: t('stage1.ytUrlPlaceholder'),
    'aria-label': t('stage1.ytUrlAria'),
    autocomplete: 'off',
    spellcheck: 'false',
    disabled: yt.submitting || running,
    value: yt.url,
    onInput: (e) => {
      syncYoutubeUrl(e.target.value);
      if (yt.error && !yt.probe) {
        yt.error = null;
        const errBox = panel.querySelector('[data-testid="yt-import-error"]');
        if (errBox) errBox.remove();
      }
    },
  });

  const probeForm = el(
    'form',
    {
      className: 'import-probe-form',
      onSubmit: async (e) => {
        e.preventDefault();
        await handleYoutubeProbe();
      },
    },
    [
      urlInput,
      el('button', {
        type: 'submit',
        className: 'btn',
        dataset: { testid: 'yt-probe-btn' },
        disabled: yt.probing || yt.submitting || running,
        text: yt.probing ? t('stage1.ytProbingBtn') : t('stage1.ytProbeBtn'),
      }),
    ]
  );
  panel.appendChild(probeForm);

  // Inline error banner (probe failure, validation error, or import error)
  if (yt.error) {
    panel.appendChild(
      el('div', {
        className: 'import-error',
        role: 'alert',
        dataset: { testid: 'yt-import-error' },
        text: translateImportError(yt.error),
      })
    );
  }

  // Row 2: Probe Result (Video information and storage options)
  if (yt.probe) {
    const probe = yt.probe;
    const chapters = Array.isArray(probe.chapters) ? probe.chapters : [];
    const probeResult = el('div', {
      className: 'import-probe-result',
      dataset: { testid: 'yt-probe-result' },
    });

    // Video metadata strip
    probeResult.appendChild(
      el('div', { className: 'import-video-meta' }, [
        el('span', {
          className: 'import-video-title',
          title: probe.title || '',
          text: probe.title || probe.video_id || '',
        }),
        el('div', { className: 'import-video-sub mono' }, [
          probe.channel
            ? el('span', { className: 'import-video-channel', title: probe.channel, text: probe.channel })
            : null,
          probe.channel && probe.duration_sec > 0 ? el('span', { 'aria-hidden': 'true', text: '·' }) : null,
          probe.duration_sec > 0 ? el('span', { text: formatSecTimecode(probe.duration_sec) }) : null,
        ]),
      ])
    );

    // Optional YouTube chapters strip
    if (chapters.length > 0) {
      const chaptersList = el(
        'div',
        {
          className: 'import-chapters-list',
          dataset: { testid: 'yt-chapters-list' },
        },
        chapters.map((ch, idx) => {
          const chStart = Math.max(0, Math.round(Number(ch.start_sec) || 0));
          const chEnd = Math.round(Number(ch.end_sec) || chStart);
          const chDur = Math.max(0, chEnd - chStart);
          const timeLabel = formatSecTimecode(chStart);
          const durLabel = chDur > 0 ? `(${formatDurationShort(chDur * 1000)})` : '';
          return el(
            'div',
            {
              className: 'import-chapter',
              dataset: { testid: `yt-chapter-item-${idx}` },
              title: `${timeLabel} · ${ch.title || ''} ${durLabel}`.trim(),
            },
            [
              el('span', { className: 'import-chapter-time mono', text: timeLabel }),
              el('span', { className: 'import-chapter-title', text: ch.title || '' }),
              durLabel ? el('span', { className: 'import-chapter-dur mono', text: durLabel }) : null,
            ]
          );
        })
      );

      probeResult.appendChild(
        el('div', { className: 'import-chapters-wrap' }, [
          el('div', { className: 'import-chapters-head mono' }, [
            el('span', { text: t('stage1.ytChaptersHeading', { count: chapters.length }) }),
          ]),
          chaptersList,
        ])
      );
    }

    const kindSelect = el(
      'select',
      {
        className: 'field-select',
        dataset: { testid: 'yt-kind-select' },
        disabled: yt.submitting || running,
        onChange: (e) => {
          yt.kind = e.target.value;
        },
      },
      YT_CLIP_KINDS.map((k) =>
        el('option', {
          value: k,
          selected: k === yt.kind,
          text: translateClipKind(k),
        })
      )
    );

    const titleInput = el('input', {
      type: 'text',
      className: 'field-input',
      dataset: { testid: 'yt-title-input' },
      placeholder: probe.title || t('stage1.ytTitlePlaceholder'),
      maxlength: '120',
      autocomplete: 'off',
      disabled: yt.submitting || running,
      value: yt.title,
      onInput: (e) => {
        yt.title = e.target.value;
      },
    });

    const submitKey = yt.error?.key === 'stage1.ytErrImportFailed'
      ? 'stage1.ytImportRetryBtn'
      : probe.saved ? 'stage1.ytOpenSaved' : 'stage1.ytImportSubmitBtn';
    const submitBtn = el('button', {
      type: 'submit',
      className: 'btn btn-primary',
      dataset: { testid: 'yt-import-submit-btn' },
      disabled: busy,
      text: yt.submitting || running ? t('stage1.ytImportingBtn') : t(submitKey),
    });

    const importForm = el(
      'form',
      {
        className: 'import-meta-form',
        dataset: { testid: 'yt-import-form' },
        onSubmit: async (e) => {
          e.preventDefault();
          await handleYoutubeImportSubmit(urlInput.value);
        },
      },
      [
        !probe.saved && el('div', { className: 'import-title-row' }, [
          el('label', { className: 'field-label' }, [t('stage1.ytTitleLabel'), titleInput]),
          el('label', { className: 'field-label' }, [t('stage1.ytKindLabel'), kindSelect]),
        ]),
        el('div', { className: 'import-title-row' }, [
          probe.saved
            ? el('span', { text: t('stage1.ytSaved') })
            : el('label', { className: 'import-keep-video' }, [
                el('input', {
                  type: 'checkbox',
                  dataset: { testid: 'yt-keep-video' },
                  disabled: busy,
                  checked: yt.keepVideo,
                  onChange: (e) => { yt.keepVideo = e.target.checked; },
                }),
                t('stage1.ytKeepVideo'),
              ]),
          submitBtn,
        ]),
      ]
    );

    probeResult.appendChild(importForm);
    panel.appendChild(probeResult);
  }

  // Row 3: Live Import Progress
  if (yt.job && yt.job.status === 'running') {
    const disconnected = yt.pollErrorCount >= YT_POLL_RETRY_LIMIT;
    const pct = Math.max(0, Math.min(100, Math.round(Number(yt.job.progress_pct) || 0)));
    const progressFill = el('div', {
      className: 'import-progress-fill',
      id: 'yt-import-progress-fill',
    });
    progressFill.style.width = `${pct}%`;

    panel.appendChild(
      el(
        'div',
        {
          className: 'import-progress mono',
          dataset: { testid: 'yt-import-progress' },
        },
        [
          el('div', { className: 'import-progress-head' }, [
            el('span', {
              id: 'yt-import-stage-label',
              role: 'status',
              text: disconnected ? t('stage1.ytProgressUnknown') : youtubeProgressLabel(yt),
            }),
            el('span', {
              id: 'yt-import-pct-label',
              text: `${pct}%`,
            }),
          ]),
          el('div', { className: 'import-progress-track' }, [progressFill]),
          disconnected && el('button', {
            type: 'button', className: 'btn', text: t('stage1.ytReconnect'),
            dataset: { testid: 'yt-reconnect' },
            onClick: () => {
              yt.pollErrorCount = 0;
              renderStageContent();
              void pollYoutubeImportJob(yt.job.job_id);
            },
          }),
        ]
      )
    );
  }

  return panel;
}

function syncYoutubeUrl(value) {
  const yt = state.ytImport;
  const previousUrl = yt.probing ? normalizeYoutubeUrl(yt.url).url : yt.probedUrl;
  const check = normalizeYoutubeUrl(value);
  yt.url = value;
  if ((yt.probing || yt.probe) && check.url !== previousUrl) {
    // Ignore both success and failure from a probe for the previous URL.
    yt.probeSeq++;
    yt.probing = false;
    yt.probe = null;
    yt.probedUrl = '';
    yt.keepVideo = false;
    yt.job = null;
    yt.error = null;
    const saved = captureEditableFocus();
    renderStageContent();
    restoreEditableFocus(saved);
  }
  return check;
}

function focusYoutubeUrlInput() {
  const input = document.querySelector('[data-testid="yt-url-input"]');
  if (input && typeof input.focus === 'function' && !input.disabled) {
    input.focus();
  }
}

function toggleYoutubeImportPanel() {
  if (isYtImportRunning()) {
    state.ytImport.open = true;
    renderStageContent();
    return;
  }
  state.ytImport.open = !state.ytImport.open;
  if (!state.ytImport.open) state.ytImport.autoSelect = false;
  renderStageContent();
  if (state.ytImport.open) {
    focusYoutubeUrlInput();
  }
}

async function openYoutubeImportPanel() {
  state.ytImport.open = true;
  if (state.stage !== 1) {
    await setStage(1);
  } else {
    renderStageContent();
  }
  focusYoutubeUrlInput();
}

function closeYoutubeImportPanel() {
  if (isYtImportRunning()) return;
  state.ytImport.open = false;
  state.ytImport.autoSelect = false;
  if (state.stage === 1) {
    renderStageContent();
  }
}

function youtubeTitle(title) {
  // Match the input maxlength without leaving half a surrogate pair in the JSON request.
  return String(title || '').trim().slice(0, 120).replace(/[\uD800-\uDBFF]$/, '');
}

function youtubeFailure(key, failure) {
  const detail = failure?.error ?? failure?.message;
  if (detail === 'video in Trash') return { key: 'stage1.ytInTrash' };
  if (detail === 'video no longer saved') return { key: 'stage1.ytMissing' };

  // Older hosts only report a message. Keep known timeouts actionable.
  const code = failure?.error_code ?? (/timed out/i.test(detail) ? 'timeout' : 'unknown');
  return { key, code };
}

async function handleYoutubeProbe() {
  const yt = state.ytImport;
  if (yt.probing || yt.submitting || isYtImportRunning()) return;

  const check = normalizeYoutubeUrl(yt.url);
  if (!check.ok) {
    yt.error = { key: check.errorKey };
    if (state.stage === 1) {
      renderStageContent();
      focusYoutubeUrlInput();
    }
    return;
  }

  yt.url = check.url;
  const seq = ++yt.probeSeq;
  yt.probing = true;
  yt.error = null;
  setStatus('');
  if (yt.job && yt.job.status !== 'running') {
    yt.job = null;
  }
  if (state.stage === 1) {
    renderStageContent();
  }

  try {
    const data = await api.probeYoutubeImport(check.url);
    if (seq !== yt.probeSeq) return;

    yt.probe = data;
    yt.probedUrl = check.url;
    yt.probing = false;
    yt.error = null;
    yt.keepVideo = false;
    yt.title = youtubeTitle(data.title);
    if (state.stage === 1) {
      const focus = captureEditableFocus();
      const inPanel = document.activeElement === document.body || document.activeElement.closest('.import-panel');
      renderStageContent();
      if (inPanel) dom.stageViewport.querySelector('[data-testid="yt-import-submit-btn"]')?.focus();
      else restoreEditableFocus(focus);
    }
  } catch (err) {
    if (seq !== yt.probeSeq) return;
    yt.probing = false;
    yt.probe = null;
    yt.error = youtubeFailure('stage1.ytErrProbeFailed', err.importFailure);
    if (state.stage === 1) {
      const saved = captureEditableFocus();
      renderStageContent();
      restoreEditableFocus(saved);
    }
  }
}

function stopYoutubeImportPoll() {
  if (state.ytImport.pollTimer) {
    clearTimeout(state.ytImport.pollTimer);
    state.ytImport.pollTimer = null;
  }
}

function youtubeProgressLabel(yt) {
  return yt.pollErrorCount >= 3 || !yt.job.stage ? t('stage1.ytChecking') : translateImportStage(yt.job.stage);
}

function syncYtProgressDom() {
  const yt = state.ytImport;
  if (state.stage !== 1 || !yt.job || yt.job.status !== 'running') return;
  const stageEl = document.getElementById('yt-import-stage-label');
  const pctEl = document.getElementById('yt-import-pct-label');
  const fillEl = document.getElementById('yt-import-progress-fill');
  if (!stageEl || !pctEl || !fillEl) {
    const saved = captureEditableFocus();
    renderStageContent();
    restoreEditableFocus(saved);
    return;
  }
  const pct = Math.max(0, Math.min(100, Math.round(Number(yt.job.progress_pct) || 0)));
  stageEl.textContent = youtubeProgressLabel(yt);
  pctEl.textContent = `${pct}%`;
  fillEl.style.width = `${pct}%`;
}

// The host has one worker per library. Share only its identity and retry
// fields with other tabs in this profile, never the pasted URL or its tokens.
function importStorageKey() {
  return 'mora.pendingImport.v1.' + state.libraryKey;
}

function pendingYoutubeImport() {
  if (!state.libraryKey) return null;
  try {
    const saved = JSON.parse(localStorage.getItem(importStorageKey()));
    if (typeof saved?.job_id === 'string' && /^[a-z0-9-]{1,64}$/.test(saved.job_id) &&
        typeof saved.clip_id === 'string' && /^yt-full-[0-9a-f]{6,88}$/.test(saved.clip_id) &&
        typeof saved.video_id === 'string' && /^[a-zA-Z0-9_-]{3,44}$/.test(saved.video_id) &&
        typeof saved.title === 'string' && YT_CLIP_KINDS.includes(saved.kind) &&
        typeof saved.keepVideo === 'boolean') return saved;
  } catch { /* Polling in this tab still works without storage. */ }
  return null;
}

function newYoutubeImport(title) {
  const { probe, kind, keepVideo } = state.ytImport;
  if (!state.libraryKey || probe.saved) return null;
  const hex = bytes => Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('');
  // A reload may interrupt the POST before its 202 reaches this page.
  // Choose the job ID up front, but leave the final clip identity to the host.
  return {
    job_id: 'web-' + hex(crypto.getRandomValues(new Uint8Array(16))),
    clip_id: 'yt-full-' + hex(new TextEncoder().encode(probe.video_id)),
    video_id: probe.video_id, title, kind, keepVideo, unconfirmed: true,
  };
}

function rememberYoutubeImport(saved) {
  try {
    const key = importStorageKey();
    // Another tab can finish this job and start the next before our 202 arrives.
    if (!saved.unconfirmed) {
      const current = localStorage.getItem(key);
      if (current !== null && JSON.parse(current)?.job_id !== saved.job_id) return;
    }
    localStorage.setItem(key, JSON.stringify(saved));
  } catch { /* Private profiles can disable storage. */ }
}

function forgetYoutubeImport(job) {
  // A slower tab may finish polling after the next import has started.
  if (!job?.job_id || pendingYoutubeImport()?.job_id !== job.job_id) return;
  try { localStorage.removeItem(importStorageKey()); } catch {}
}

function savedYoutubeClipMatches(clip, saved) {
  return clip.id === saved.clip_id && clip.youtube?.video_id === saved.video_id &&
    clip.title === saved.title && clip.kind === saved.kind && clip.youtube.has_video === saved.keepVideo;
}

function restoreYoutubeImport() {
  const yt = state.ytImport;
  const saved = pendingYoutubeImport();
  if (!saved || yt.open || yt.job || yt.submitting || yt.probing) return;
  if (state.clips.some(c => savedYoutubeClipMatches(c, saved))) {
    forgetYoutubeImport(saved);
    return;
  }
  watchYoutubeImport(saved, !state.clip && state.stage === 1);
}

function watchYoutubeImport(saved, autoSelect, preserveForm = false) {
  state.ytImport.submitSeq++;
  const { job_id, clip_id, video_id, title, kind, keepVideo, unconfirmed } = saved;
  const url = 'https://youtu.be/' + video_id;
  if (!preserveForm) Object.assign(state.ytImport, {
    url, probedUrl: url, probe: { video_id, title }, title, kind, keepVideo,
  });
  Object.assign(state.ytImport, {
    job: { job_id, clip_id, status: 'running', unconfirmed }, open: true, autoSelect,
    submitting: false, pollErrorCount: 0, error: null,
  });
  if (state.stage === 1) renderStageContent();
  void pollYoutubeImportJob(job_id);
}

async function finalizeYoutubeImportDone(job, refreshedList = null) {
  stopYoutubeImportPoll();
  const yt = state.ytImport;
  // The old selection is still visible while the library index is loading.
  // Keep the panel in charge of Enter until we can hand off to the new row.
  yt.submitting = true;
  const opening = {};
  yt.opening = opening;
  renderProgress();
  const targetClipId = job?.clip?.id || job?.clip_id;
  const targetTitle = job?.clip?.title || yt.title || targetClipId;
  let refreshFailed = false;
  try {
    const listData = refreshedList ?? await api.listClips();
    if (!Array.isArray(listData.clips) || !listData.clips.some(c => c.id === targetClipId)) {
      refreshFailed = true;
    } else {
      state.clips = listData.clips;
    }
  } catch {
    refreshFailed = true;
  }

  // The worker has committed the clip. Keep its row accessible even if the
  // index is stale, without discarding other rows or resubmitting the import.
  if (refreshFailed && job?.clip?.id && !state.clips.some(c => c.id === targetClipId)) {
    state.clips = [...state.clips, job.clip];
  }
  state.clipLoadState = state.clips.length > 0 ? 'ready' : 'empty';

  forgetYoutubeImport(yt.job);
  Object.assign(yt, { submitting: false, error: null, job: null, open: false, probe: null });
  let openFailed = false;
  if (yt.opening === opening) yt.opening = null;
  if (state.stage === 1 && targetClipId && yt.autoSelect) {
    const opened = await selectClip(targetClipId, {
      fromImport: true, requested: opening.requested, transcriptionJob: job.published_batches ? job : null,
    });
    openFailed = opened === false && yt.autoSelect;
  } else renderProgress();
  // Editing a slice can cancel auto-selection while details are loading.
  if (state.stage === 1 && (openFailed || !targetClipId || !yt.autoSelect)) {
    const saved = captureEditableFocus();
    renderStageContent();
    restoreEditableFocus(saved);
  }
  const message = openFailed ? 'status.ytOpenFailed'
    : refreshFailed ? 'status.ytRefreshFailed'
    : job.published_batches && job.status !== 'done' ? 'transcription.ready'
    : job.stage === 'saved' ? 'status.ytSaved' : 'status.ytImportDone';
  setStatus(t(message, { title: targetTitle }), openFailed || refreshFailed ? 'info' : 'ok', 6000);
}

function finalizeYoutubeImportError(job, fallbackErr = null) {
  stopYoutubeImportPoll();
  const yt = state.ytImport;
  forgetYoutubeImport(yt.job);
  yt.submitting = false;
  yt.job = job || null;
  yt.open = true;

  yt.error = youtubeFailure('stage1.ytErrImportFailed', job || fallbackErr);
  if (yt.error.key === 'stage1.ytInTrash' || yt.error.key === 'stage1.ytMissing') {
    yt.probe = null;
  }

  if (state.stage === 1) {
    const saved = captureEditableFocus();
    renderStageContent();
    restoreEditableFocus(saved);
    dom.stageViewport.querySelector('.import-error')?.scrollIntoView({ block: 'nearest' });
  } else {
    setStatus(
      translateImportError(yt.error),
      'error',
      4800
    );
  }
}

function scheduleYoutubeImportPoll(jobId) {
  stopYoutubeImportPoll();
  state.ytImport.pollTimer = setTimeout(() => {
    state.ytImport.pollTimer = null;
    pollYoutubeImportJob(jobId);
  }, YT_POLL_INTERVAL_MS);
}

function youtubeImportTitle(yt) {
  return youtubeTitle(yt.title) || youtubeTitle(yt.probe.title) || yt.probe.video_id;
}

function matchesYoutubeJob(expected, job) {
  if (!expected.clip_id) return true;
  const yt = state.ytImport;
  const reuseSaved = job.status === 'done' && job.stage === 'saved' &&
    job.clip?.id === job.clip_id && job.clip?.youtube?.video_id === yt.probe.video_id;
  if (job.job_id !== expected.job_id ||
      (!reuseSaved && (job.clip_id !== expected.clip_id || (job.clip && job.clip.id !== expected.clip_id))) ||
      (job.clip?.youtube && job.clip.youtube.video_id !== yt.probe.video_id)) return false;
  if (!expected.job_id.startsWith('web-')) return true;
  const options = job.options;
  return options?.library_key === state.libraryKey && options.video_id === yt.probe.video_id &&
    options.title === youtubeImportTitle(yt) &&
    options.kind === yt.kind && options.keep_video === yt.keepVideo;
}

async function pollYoutubeImportJob(jobId) {
  const yt = state.ytImport;
  const watched = yt.job;
  if (watched?.job_id !== jobId) return;
  let nextJob;
  let missing = false;
  try {
    nextJob = await api.getYoutubeImportJob(jobId);
    missing = !matchesYoutubeJob(watched, nextJob);
  } catch (err) {
    // A GET following an interrupted POST can arrive before the POST itself.
    missing = err.status === 404 && (!watched.unconfirmed || yt.pollErrorCount >= 2);
  }
  if (yt.job !== watched) return;

  if (!nextJob || missing) {
    // Losing a progress response tells us nothing about the worker's result.
    // A host restart can also discard the job after it committed the clip.
    if (missing || ++yt.pollErrorCount >= YT_POLL_RETRY_LIMIT) {
      const list = await api.listClips().catch(() => null);
      if (yt.job !== watched) return;
      if (list?.library_key && list.library_key === state.libraryKey && Array.isArray(list.clips)) {
        const clip = list.clips.find(c => savedYoutubeClipMatches(c, {
          clip_id: watched.clip_id, video_id: yt.probe.video_id,
          title: youtubeImportTitle(yt), kind: yt.kind, keepVideo: yt.keepVideo,
        }));
        if (clip) return finalizeYoutubeImportDone({ status: 'done', clip }, list);
        if (missing) return finalizeYoutubeImportError(null, { error_code: 'interrupted' });
      }
      yt.pollErrorCount = YT_POLL_RETRY_LIMIT;
      if (state.stage === 1) {
        const saved = captureEditableFocus();
        renderStageContent();
        restoreEditableFocus(saved);
      } else setStatus(t('stage1.ytProgressUnknown'), 'info', 6000);
      return;
    }
  } else {
    yt.pollErrorCount = 0;
    if (nextJob.status === 'done' || nextJob.published_batches) return finalizeYoutubeImportDone(nextJob);
    if (nextJob.status === 'error') return finalizeYoutubeImportError(nextJob);
    yt.job = nextJob;
  }
  syncYtProgressDom();
  scheduleYoutubeImportPoll(jobId);
}

async function handleYoutubeImportSubmit(url) {
  const yt = state.ytImport;
  if (!yt.probe || yt.probing || yt.submitting || isYtImportRunning()) return;
  const check = syncYoutubeUrl(url);
  if (!check.ok || check.url !== yt.probedUrl) return;

  const clipTitle = youtubeImportTitle(yt);

  // A second tab may have probed the same video before the first submitted it.
  // Reuse its job only if the form settings match.
  const pending = pendingYoutubeImport();
  if (!yt.probe.saved && pending && pending.video_id === yt.probe.video_id && pending.title === clipTitle &&
      pending.kind === yt.kind && pending.keepVideo === yt.keepVideo) {
    watchYoutubeImport(pending, true);
    return;
  }

  const seq = ++yt.submitSeq;
  const operation = newYoutubeImport(clipTitle);
  if (operation && !pending) rememberYoutubeImport(operation);
  stopYoutubeImportPoll();
  yt.submitting = true;
  yt.autoSelect = true;
  yt.error = null;
  yt.job = null;
  yt.pollErrorCount = 0;
  setStatus('');
  if (state.stage === 1) {
    renderStageContent();
  }

  try {
    const job = await api.startYoutubeImport({
      library_key: state.libraryKey,
      operation_id: operation?.job_id,
      url: check.url,
      video_id: yt.probe.video_id,
      keep_video: yt.keepVideo,
      reuse_only: Boolean(yt.probe.saved),
      title: clipTitle,
      kind: yt.kind || 'podcast',
    });

    if (seq !== yt.submitSeq) return;
    if (operation && job.job_id && job.clip_id && !matchesYoutubeJob(operation, job)) {
      watchYoutubeImport(operation, yt.autoSelect, true);
      return;
    }
    if (operation && (!job.job_id || !job.clip_id)) forgetYoutubeImport(operation);
    yt.submitting = false;
    yt.job = job;
    yt.open = true;

    if (job.status === 'done') {
      await finalizeYoutubeImportDone(job);
      return;
    }
    if (job.status === 'error') {
      finalizeYoutubeImportError(job);
      return;
    }

    if (state.stage === 1) {
      renderStageContent();
      dom.stageViewport.querySelector('.import-progress')?.scrollIntoView({ block: 'nearest' });
    }
    if (job.job_id) {
      if (operation && job.clip_id) rememberYoutubeImport({
        ...operation, job_id: job.job_id, clip_id: job.clip_id, unconfirmed: false,
      });
      scheduleYoutubeImportPoll(job.job_id);
    }
  } catch (err) {
    if (seq !== yt.submitSeq) return;
    if (operation && !err.status) {
      watchYoutubeImport(operation, yt.autoSelect, true);
      return;
    }
    if (operation) forgetYoutubeImport(operation);
    finalizeYoutubeImportError(null, err.importFailure);
  }
}

// --- Stage 2: Blind Dictation (One-Focus Canvas + Zero-Leakage Spoiler Guard) ---
function buildStage2BarHints() {
  return [
    el('span', { className: 'hint-pair' }, [el('kbd', { text: 'Tab' }), t('stage2.barReplay')]),
    el('span', { className: 'hint-pair' }, [el('kbd', { text: 'Alt' }), t('stage2.barPeek')]),
    el('span', { className: 'hint-pair' }, [el('kbd', { text: 'Enter' }),
      t(state.lastGrade?.report.passed ? 'stage2.barNext' : 'stage2.barGrade')]),
    el('span', { className: 'hint-pair' }, [el('kbd', { text: 'Ctrl+Enter' }), t('stage2.barNext')]),
  ];
}

function showDraftConflict(input) {
  const box = document.getElementById('draft-conflict');
  const draft = input.draft;
  const show = draft?.other != null;
  if (!show && box.hidden) return;
  document.getElementById('grade-submit-btn').disabled = show;
  if (!show) {
    box.hidden = true;
    box.replaceChildren();
    return;
  }
  const choose = async (keep) => {
    await draft.resolve(keep);
    if (!input.isConnected || input.draft !== draft) return;
    updateDraftEditor(input);
    input.focus();
  };
  box.hidden = false;
  box.replaceChildren(
    el('strong', { text: t('stage2.draftConflict') }),
    el('div', { className: 'draft-other', dataset: { testid: 'draft-other' },
      text: draft.other || t('stage2.draftCleared') }),
    el('div', { className: 'section-head-actions' }, [
      el('button', { type: 'button', className: 'btn', text: t('stage2.keepDraft'),
        dataset: { testid: 'draft-keep' }, onClick: () => choose(true) }),
      el('button', { type: 'button', className: 'btn', text: t('stage2.useDraft'),
        dataset: { testid: 'draft-use' }, onClick: () => choose(false) }),
    ]),
  );
}

function updateDraftEditor(input) {
  const graded = state.lastGrade;
  resetGrade();
  if (graded) {
    renderStage2Diff();
    updateStage2SpoilerDom();
  }
  if (input.value !== input.draft.text) input.value = input.draft.text;
  autoResizeTextarea(input);
  showDraftConflict(input);
}

// A pending write can outlive the textarea that started it.
function watchDraftWrite(input) {
  const draft = input.draft;
  draft?.ready?.then(() => {
    if (input.isConnected && input.draft === draft) showDraftConflict(input);
  });
}

function editDictation(input) {
  if (!input.draft || !input.isConnected || input.composing) return;
  input.draft.edit(input.value);
  updateDraftEditor(input);
  watchDraftWrite(input);
}

function refreshDictation(event) {
  const input = document.getElementById('dictation-input');
  const draft = input?.draft;
  if (!draft || input.composing) return;
  if (event.type === 'storage' && event.key !== draft.key) return;
  if (input.value !== (state.lastGrade?.answer ?? draft.text)) editDictation(input);
  else if (draft.refresh()) updateDraftEditor(input);
}

function renderStage2() {
  const root = el('section', {
    className: 'stage-container stage-blind',
    dataset: { testid: 'stage-view-2' },
  });

  // Top status & compact controls
  const header = el('div', { className: 'blind-header' }, [
    el('div', { className: 'blind-status-group' }, [
      el('span', {
        className: 'pill',
        id: 'spoiler-status-badge',
        dataset: { testid: 'spoiler-status-badge' },
        text: t('stage2.badgeBlind'),
      }),
      el('span', { className: 'blind-empty-marker', id: 'blind-empty-marker' }),
    ]),
    el('div', { className: 'blind-controls' }, [
      el('button', {
        type: 'button',
        className: `pill${state.dictationMode === 'cloze' ? ' is-accent' : ''}`,
        id: 'dictation-mode-toggle',
        dataset: { testid: 'dictation-mode-toggle' },
        onClick: () => toggleDictationMode(),
        text: state.dictationMode === 'cloze' ? t('stage2.modeCloze') : t('stage2.modeFull'),
      }),
      el('button', {
        type: 'button',
        className: 'pill',
        id: 'peek-hold-btn',
        dataset: { testid: 'peek-hold-btn' },
        title: t('stage2.peekHoldTitle'),
        onPointerdown: (e) => {
          e.preventDefault();
          state.altHeld = true;
          requestPeek(1);
        },
        onPointerup: () => releasePeek(),
        onPointerleave: () => releasePeek(),
        onPointercancel: () => releasePeek(),
        text: t('stage2.peekHoldBtn'),
      }),
      el('button', {
        type: 'button',
        className: 'pill',
        id: 'unlock-btn',
        dataset: { testid: 'unlock-btn' },
        title: t('stage2.unlockTitle'),
        onClick: () => {
          toggleUnlockCurrentSegment();
          focusDictationInput();
        },
        text: t('stage2.unlockBtn'),
      }),
    ]),
  ]);

  // Spoiler Guard Zone (ZERO transcript characters in DOM while hidden!)
  const spoilerZone = el('div', { className: 'spoiler-zone', id: 'spoiler-zone' }, [
    el('div', {
      className: 'spoiler-peek-strip',
      id: 'spoiler-peek-strip',
      dataset: { testid: 'spoiler-peek-strip' },
    }),
    el('div', {
      className: 'spoiler-unlocked-box',
      id: 'spoiler-unlocked-text',
      dataset: { testid: 'spoiler-unlocked-text' },
    }),
  ]);

  // Optional Cloze L1 blank scaffold (no letters!)
  const clozeBox = el('div', {
    className: 'cloze-scaffold',
    id: 'cloze-scaffold',
    dataset: { testid: 'cloze-scaffold' },
  });

  // Preserve the draft and caret while controls change.
  const draft = state.session.openDraft(state.clip, currentSegment(), state.practiceRange);
  const grade = state.lastGrade;
  // Passing removes the local draft. Carry the learner's own answer through
  // stage changes, unless a newer draft was saved while the editor was away.
  if (grade && (draft?.other != null || draft?.text !== (grade.report.passed ? '' : grade.answer))) resetGrade();
  const textarea = el('textarea', {
    id: 'dictation-input',
    rows: 2,
    dataset: { testid: 'dictation-input' },
    placeholder: t('stage2.inputPlaceholder'),
    'aria-label': t('stage2.inputPlaceholder'),
    spellcheck: 'false',
    autocomplete: 'off',
    autocorrect: 'off',
    autocapitalize: 'off',
    value: draft?.text || state.lastGrade?.answer || '',
    onInput: (e) => editDictation(e.target),
    onCompositionstart: e => { e.target.composing = true; },
    onCompositionend: e => {
      e.target.composing = false;
      editDictation(e.target);
    },
    onKeydown: (e) => {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        advanceToNextSegmentAndPlay();
        return;
      }
      if (e.key === 'Enter' && !e.shiftKey && !e.altKey) {
        e.preventDefault();
        submitDictationGrade();
      }
    },
  });

  textarea.draft = draft;
  const conflict = el('div', {
    className: 'draft-conflict', id: 'draft-conflict', hidden: true, role: 'status',
    dataset: { testid: 'draft-conflict' },
  });
  const editorBar = el('div', { className: 'dictation-bar mono' }, [
    el('div', { className: 'dictation-bar-hints', id: 'dictation-bar-hints' }, buildStage2BarHints()),
    el('div', { className: 'dictation-bar-actions' }, [
      el('button', {
        type: 'button',
        className: 'btn btn-primary',
        id: 'grade-submit-btn',
        dataset: { testid: 'grade-submit-btn' },
        onClick: () => {
          submitDictationGrade();
          focusDictationInput();
        },
        text: t('stage2.gradeBtn'),
      }),
    ]),
  ]);

  const editorWrap = el('div', { className: 'dictation-editor-wrap' }, [clozeBox, textarea, conflict, editorBar]);

  // 4-Tier Diff Output (empty until graded!)
  const diffOutput = el('div', {
    className: 'diff-output',
    id: 'diff-output',
    dataset: { testid: 'diff-output' },
  });

  root.append(header, spoilerZone, editorWrap, diffOutput);
  dom.stageViewport.appendChild(root);

  autoResizeTextarea(textarea);
  showDraftConflict(textarea);
  watchDraftWrite(textarea);
  updateStage2SpoilerDom();
  updateStage2ClozeDom();
  renderStage2Diff();
}

function refreshStage2I18nInPlace() {
  // Updates Stage 2 chrome in place without destroying #dictation-input or leaking Spoiler Guard text.
  const modeBtn = document.getElementById('dictation-mode-toggle');
  if (modeBtn) {
    modeBtn.textContent = state.dictationMode === 'cloze' ? t('stage2.modeCloze') : t('stage2.modeFull');
  }
  const peekBtn = document.getElementById('peek-hold-btn');
  if (peekBtn) {
    peekBtn.textContent = t('stage2.peekHoldBtn');
    peekBtn.title = t('stage2.peekHoldTitle');
  }
  const unlockBtn = document.getElementById('unlock-btn');
  if (unlockBtn) {
    unlockBtn.title = t('stage2.unlockTitle');
  }
  const ta = document.getElementById('dictation-input');
  if (ta) {
    ta.placeholder = t('stage2.inputPlaceholder');
    ta.setAttribute('aria-label', ta.placeholder);
    showDraftConflict(ta);
  }
  updateStage2SpoilerDom();
  renderStage2Diff();
}

const supportsFieldSizing = CSS.supports('field-sizing', 'content');

function autoResizeTextarea(ta) {
  if (!ta || supportsFieldSizing) return;
  ta.style.height = 'auto';
  const borderHeight = ta.offsetHeight - ta.clientHeight;
  ta.style.height = `${ta.scrollHeight + borderHeight}px`;
}

function focusDictationInput() {
  const ta = document.getElementById('dictation-input');
  if (ta && !state.palette.open) {
    ta.focus();
  }
}

function syncStage2OnSegmentChange() {
  hideTranslation();
  const ta = document.getElementById('dictation-input');
  if (ta) {
    ta.draft = state.session.openDraft(state.clip, currentSegment(), state.practiceRange);
    ta.value = ta.draft?.text ?? '';
    showDraftConflict(ta);
    watchDraftWrite(ta);
    autoResizeTextarea(ta);
    ta.focus();
  }
  updateStage2SpoilerDom();
  updateStage2ClozeDom();
  renderStage2Diff();
}

function updateStage2SpoilerDom() {
  const badge = document.getElementById('spoiler-status-badge');
  const emptyMarker = document.getElementById('blind-empty-marker');
  const peekStrip = document.getElementById('spoiler-peek-strip');
  const unlockedBox = document.getElementById('spoiler-unlocked-text');
  const unlockBtn = document.getElementById('unlock-btn');
  if (!badge || !emptyMarker || !peekStrip || !unlockedBox) return;

  const seg = currentSegment();

  // Always clear both text-bearing nodes first before selectively rendering!
  peekStrip.replaceChildren();
  unlockedBox.replaceChildren();

  badge.className = 'pill';

  if (state.spoiler.mode === 'peeking') {
    const lvl = state.spoiler.level;
    badge.classList.add('is-accent');
    badge.textContent = t('stage2.badgePeek', { level: lvl });
    emptyMarker.hidden = true;

    const pips = [1, 2, 3, 4].map((n) =>
      el('span', {
        className: `peek-pip mono${n === lvl ? ' is-active' : ''}`,
        text: `L${n}`,
      })
    );
    peekStrip.append(
      el('div', { className: 'peek-meta mono' }, [
        el('span', { text: t('stage2.peekMeta') }),
        el('div', { className: 'peek-pips' }, pips),
      ]),
      el('div', {
        className: 'peek-text',
        text: state.spoiler.loading ? '...' : state.spoiler.text || '',
      })
    );
  } else if (state.spoiler.mode === 'unlocked') {
    badge.classList.add('is-amber');
    badge.textContent = t('stage2.badgeUnlocked');
    emptyMarker.hidden = true;
    unlockedBox.textContent = state.spoiler.text || '';
    if (unlockBtn) unlockBtn.textContent = t('stage2.hideBtn');
  } else {
    // Hidden: ZERO transcript characters in DOM
    badge.textContent = t('stage2.badgeBlind');
    emptyMarker.hidden = false;
    emptyMarker.textContent = !seg
      ? t('stage2.noSegment')
      : state.lastGrade?.report.passed ? t('stage2.emptyPassed') : t('stage2.emptyGuarded');
    if (unlockBtn) unlockBtn.textContent = t('stage2.unlockBtn');
  }

  updateShellHeaderAndTelemetry();
}

function updateStage2ClozeDom() {
  const box = document.getElementById('cloze-scaffold');
  if (!box) return;
  box.replaceChildren();
  if (state.dictationMode !== 'cloze') return;
  if (state.clozeHint && state.clozeHint.key === segKey() && state.clozeHint.text) {
    box.textContent = state.clozeHint.text;
  }
}

function renderStage2Diff() {
  const box = document.getElementById('diff-output');
  if (!box) return;
  box.replaceChildren();

  const grade = state.lastGrade;
  document.getElementById('dictation-bar-hints').replaceChildren(...buildStage2BarHints());
  document.getElementById('grade-submit-btn').textContent =
    t(grade?.report.passed ? 'stage2.diffNextBtn' : 'stage2.gradeBtn');
  if (!grade || grade.key !== segKey() || !grade.report) return;

  const rep = grade.report;
  const issues = Array.isArray(rep.issues) ? rep.issues : [];
  const notes = Array.isArray(rep.accepted_notes) ? rep.accepted_notes : [];

  const wordCount = rep.word_count ?? rep.total_ref_tokens ?? '';
  const accText =
    typeof rep.accuracy === 'number' ? ` · ${Math.round(rep.accuracy * 100)}%` : '';
  const errCount = rep.hard_token_errors ?? issues.length;
  const verdictPill = el('span', {
    className: `pill ${rep.passed ? 'is-green' : 'is-red'}`,
    dataset: { testid: 'diff-verdict' },
    text: rep.passed
      ? t('stage2.diffPass', {
          words: wordCount !== '' ? t('stage2.diffPassWords', { count: wordCount }) : '',
          acc: accText,
        })
      : t('stage2.diffIssues', {
          count: errCount,
          plural: errCount === 1 ? '' : 'S',
          acc: accText,
        }),
  });

  const toggle = el('button', {
    type: 'button', className: 'pill', dataset: { testid: 'toggle-feedback' },
    text: t(grade.collapsed ? 'stage2.showFeedback' : 'stage2.hideFeedback'),
    'aria-expanded': String(!grade.collapsed),
    onClick: () => {
      grade.collapsed = !grade.collapsed;
      renderStage2Diff();
      focusDictationInput();
    },
  });
  const hint = rep.passed ? null : el('span', { className: 'mono muted-note', text: t('stage2.diffFailHint') });
  box.append(el('div', { className: 'diff-head' }, [verdictPill, hint, toggle]));
  if (grade.collapsed) return;

  // Inline color-coded token stream
  const inlineToks = buildInlineDiffTokens(rep, grade.hypothesis);
  const tokWrap = el(
    'div',
    { className: 'diff-tokens', lang: 'en' },
    inlineToks.map((t) =>
      el(
        'span',
        {
          className: `diff-tok tier-${t.color}`,
          dataset: { tier: t.color },
        },
        [
          t.context ? el('span', {}, [
            ...t.context.map(({ word, extra }) =>
              el('span', { className: extra ? 'diff-strike' : '', text: word + ' ' })
            ),
            '→ ',
          ]) : null,
          t.strike ? el('span', { className: 'diff-strike', text: t.strike }) : null,
          t.text ? el('span', { text: t.text }) : null,
        ]
      )
    )
  );

  box.append(tokWrap);

  // Explicit structured issue chips
  if (issues.length > 0) {
    const issueRow = el(
      'div',
      { className: 'diff-issues-list' },
      issues.map((iss) => {
        const meta = classifyDiffTier(iss.tier);
        const r = diffWords(iss.ref_tokens);
        const h = diffWords(iss.hyp_tokens);
        const detail = r && h ? `${h} -> ${r}` : r ? `+ ${r}` : `- ${h}`;
        return el(
          'span',
          {
            className: `diff-issue-chip tier-${meta.color}`,
            dataset: { tier: meta.color },
          },
          [el('span', { className: 'diff-issue-tag', text: meta.label }), el('span', { text: detail })]
        );
      })
    );
    box.appendChild(issueRow);
    // For a long sentence the word-by-word comparison can push the editor
    // off screen. Put the first correction next to the score in that case.
    const editor = document.getElementById('dictation-input');
    const first = issueRow.firstElementChild;
    if (editor && first && first.getBoundingClientRect().bottom - editor.getBoundingClientRect().top >
        dom.stageViewport.clientHeight) {
      tokWrap.before(issueRow);
    }
  }

  // Subtle accepted notes (contraction ok, proper noun ok, stutter cleaned)
  if (notes.length > 0) {
    const notesRow = el(
      'div',
      { className: 'accepted-notes', dataset: { testid: 'accepted-notes' } },
      notes.map((n) => el('span', { className: 'pill is-green', text: formatAcceptedNote(n) }))
    );
    box.appendChild(notesRow);
  }
}

// --- Stage 3: Deep Understanding & Blind Spots ---
function renderStage3() {
  const root = el('section', {
    className: 'stage-container',
    dataset: { testid: 'stage-view-3', clipEditor: '' },
    onPointerdown: event => {
      if (!event.target.closest('#note-options, button, input, label, textarea, select, a')) {
        clearNoteSelection();
      }
    },
  });

  // Context card (Prev / Active with highlighted weak forms / Next)
  const contextCard = el('div', { className: 'deep-context-card', id: 'deep-context-card' });

  // Coach grid (Weak forms + Structure/Collocations)
  const coachGrid = el('div', { className: 'deep-grid', id: 'deep-coach-grid' });

  // Blind Spots panel
  const bsPanel = el('div', { className: 'panel', id: 'deep-blindspot-panel' });

  const questions = questionPanel({
    el, includeOption, selection: noteSelection,
    async ask(payload) {
      const clipId = state.activeClipId;
      const source = payload.selection?.source;
      if (!source) return api.ask(clipId, currentSegment().id, payload);
      const lesson = await api.getSegmentCoach(clipId, source.id);
      if (!root.isConnected || currentLesson()?.lesson_key !== payload.lesson_key) throw new Error('HTTP 409');
      return api.ask(clipId, source.id, {
        ...payload, lesson_key: lesson.lesson_key,
        selection: inSentence(payload.selection, lesson.context, state.clip.segments),
      });
    },
    pin: span => {
      const options = document.getElementById('note-options');
      if (!options) return;
      options.savedRange = span || '';
      window.getSelection().removeAllRanges();
      updateSaveNoteButton();
    },
  });
  root.onQuestion = span => {
    if (!root.isConnected) return;
    if (!questions.hidden) return questions.focusQuestion(span);
    openCoachSettings({
      onReady() {
        // Saving settings reloads the lesson. Only resume the original word
        // if its sentence or example still belongs to this mounted panel.
        if (!root.isConnected || questions.hidden) return;
        const lesson = currentLesson();
        if (span.example ? lesson?.examples?.includes(span.sentence) : lesson?.context?.sentence === span.sentence) {
          questions.focusQuestion(span);
        }
      },
    });
  };
  root.append(contextCard, questions, coachGrid, bsPanel);
  dom.stageViewport.appendChild(root);

  renderStage3Context();
  renderStage3Coach();
  renderStage3Blindspots();
  attachDictionary(root, { el, audio, onQuestion: root.onQuestion });
}

function extractWeakFormPhrase(item) {
  if (typeof item === 'string') return item;
  return item?.phrase || item?.token || item?.word || item?.surface || '';
}

function extractWeakFormDetail(item) {
  if (typeof item === 'string') return '';
  return item?.explanation || item?.note || item?.zh || item?.detail || item?.reason || '';
}

function extractWeakFormIpa(item) {
  if (typeof item === 'string') return '';
  return item?.reduction || item?.ipa || item?.spoken || '';
}

function buildHighlightedTextNodes(text, weakPhrases) {
  if (!text) return [];
  const terms = Array.from(
    new Set(
      (weakPhrases || [])
        .map((w) => extractWeakFormPhrase(w).trim())
        .filter((w) => w.length > 0)
    )
  ).sort((a, b) => b.length - a.length);

  if (terms.length === 0) return [document.createTextNode(text)];

  const escaped = terms.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  const re = new RegExp(`\\b(${escaped.join('|')})\\b`, 'gi');
  const nodes = [];
  let lastIdx = 0;
  let match;
  while ((match = re.exec(text)) !== null) {
    if (match.index > lastIdx) {
      nodes.push(document.createTextNode(text.slice(lastIdx, match.index)));
    }
    nodes.push(el('span', { className: 'weak-inline', text: match[0] }));
    lastIdx = match.index + match[0].length;
  }
  if (lastIdx < text.length) {
    nodes.push(document.createTextNode(text.slice(lastIdx)));
  }
  return nodes;
}

const onlineCoach = createCoach({
  state, el, apiJson, currentLesson, openSettings: openCoachSettings,
  update(data) {
    // Keep the learner's selection, comment and checkboxes during generation.
    const options = document.getElementById('note-options');
    if (!options) return;
    let translation = document.querySelector('#deep-context-card .note-translation');
    if (!translation) {
      translation = el('div', { className: 'note-translation', dataset: { studyText: true } });
      options.before(translation);
    }
    translation.textContent = data.translation;
    const input = options.querySelector('input[name=translation]');
    if (input) input.value = data.translation;
    else options.querySelector('.note-extras').before(
      includeOption('translation', data.translation, t('notes.translation'), true)
    );
    renderStage3Coach();
    updateSaveNoteButton();
  },
});

function currentLesson() {
  return state.coach.key === segKey() ? state.coach.data : null;
}

function onTranscriptContextChanged() {
  hideTranslation();
  document.querySelector('.word-card:popover-open')?.hidePopover();
  state.coach = { key: null, data: null, loading: false, error: null };
  if (state.stage !== 3) return;
  audio.stopNative(true);
  renderStage3Context();
  void loadStageResources();
}

// Keep lessonSelection's three states when focus moves into the note form.
// An ambiguous range (null) must never become a whole-sentence draft ('').
function noteSelection() {
  const options = document.getElementById('note-options');
  const selection = lessonSelection();
  if (!options) return selection;
  if (selection === '') return options.savedRange;
  options.savedRange = '';
  return selection;
}

function clearNoteSelection() {
  const options = document.getElementById('note-options');
  if (!options || options.savedRange === '') return;
  options.savedRange = '';
  updateSaveNoteButton();
}

function updateSaveNoteButton() {
  const button = document.getElementById('save-note');
  if (!button) return;
  const selection = noteSelection();
  const questions = document.querySelector('.lesson-questions');
  questions?.setTarget(selection);
  const play = document.getElementById('play-selection');
  const timing = selectionWindow(currentLesson()?.context, state.clip?.words, selection);
  play.hidden = !timing;
  if (timing) play.title = `${formatMs(timing.start_ms)} – ${formatMs(timing.end_ms)}`;
  const options = document.getElementById('note-options');
  const pinned = options.querySelector('.pinned-selection');
  pinned.hidden = !options.savedRange || !questions?.hidden;
  if (!pinned.hidden) pinned.textContent = t('notes.clearSelection', { text: selection.text });
  const translated = options.querySelector('[name=translation]');
  if (translated) translated.parentElement.hidden = Boolean(selection?.example);
  button.textContent = t(selection ? 'notes.saveSelection' : 'notes.saveSentence');
  button.title = t(selection === null ? 'notes.selectWithin' : 'notes.saveHelp');
  button.disabled = selection === null || button.hasAttribute('aria-busy');
}

async function saveStudyNote() {
  if (state.selection?.loading) return;
  const button = document.getElementById('save-note');
  const seg = currentSegment();
  if (!button || !seg || button.hasAttribute('aria-busy')) return;
  const selection = noteSelection();
  if (selection === null) {
    setStatus(t('notes.selectWithin'), 'error');
    return;
  }
  const source = selection?.source;
  const clip = state.clip;
  const coach = currentLesson();
  const options = document.getElementById('note-options');
  const chosen = name => Array.from(options.querySelectorAll(`[name="${name}"]:checked`));
  const card = document.getElementById('deep-context-card');
  card.saving = true;
  button.setAttribute('aria-busy', 'true');
  button.disabled = true;
  options.inert = true;
  try {
    // Snapshot the marked items before looking up a neighboring sentence.
    const draft = {
      selected_text: selection?.text || seg.text,
      whole_sentence: !selection,
      sentence: selection?.example ? selection.sentence : coach?.context?.sentence,
      example: Boolean(selection?.example),
      translation: selection?.example ? null : (coach?.translation || seg.translation)?.trim() || null,
      omit_translation: Boolean(options.querySelector('[name=translation]') && !chosen('translation').length),
      explanations: chosen('explanation').map(input => input.value),
      answers: chosen('answer').map(input => input.reply ?? coach.answers[input.value]),
      comment: options.querySelector('textarea').value,
    };
    if (source) {
      const lesson = await api.getSegmentCoach(clip.id, source.id);
      draft.sentence = inSentence(selection, lesson.context, clip.segments).sentence;
      draft.translation = lesson.translation || null;
    }
    const confirmed = await saveNoteOnce(api, state.libraryKey, clip.id, source?.id ?? seg.id, draft);
    if (!confirmed) {
      setStatus(t('notes.unconfirmed'), 'error');
      return;
    }
    const saved = card.querySelector('#note-options') ?? card.draft ?? options;
    saved.querySelector('textarea').value = '';
    saved.savedRange = '';
    saved.open = false;
    for (const input of saved.querySelectorAll('input')) input.checked = input.defaultChecked;
    setStatus(t('notes.saved'), 'ok');
  } catch (err) {
    setStatus(t('status.saveFailed', { error: err.message }), 'error');
  } finally {
    card.saving = false;
    const current = card.querySelector('#note-options');
    if (current) current.inert = false;
    card.querySelector('#save-note')?.removeAttribute('aria-busy');
    updateSaveNoteButton();
  }
}

function renderNoteOptions(translation) {
  function keepSelection() {
    const selection = lessonSelection();
    if (selection === '') return;
    options.savedRange = selection;
    window.getSelection().removeAllRanges();
  }

  const options = el('details', {
    id: 'note-options', className: 'note-options',
    onPointerdown: keepSelection,
    onFocusin: keepSelection,
    onToggle: () => { if (!options.open && options.isConnected) clearNoteSelection(); },
  }, [
    el('summary', { dataset: { testid: 'note-options' }, text: t('notes.options') }),
    el('button', {
      type: 'button', className: 'btn pinned-selection', hidden: true,
      onClick: clearNoteSelection,
    }),
    translation ? includeOption('translation', translation, t('notes.translation'), true) : null,
    el('div', { className: 'note-extras' }),
    el('textarea', {
      className: 'field-input', rows: 2, dataset: { testid: 'new-note-comment' },
      placeholder: t('notes.comment'), 'aria-label': t('notes.comment'),
    }),
  ]);
  options.savedRange = '';
  return options;
}

function includeOption(name, value, text, checked = false) {
  return el('label', {}, [
    el('input', { type: 'checkbox', dataset: { testid: 'include-' + name }, name, value, checked }), text,
  ]);
}

function openStudyNotes() {
  hideTranslation();
  if (isCapturingAudio()) {
    setStatus(t('notes.finishRecording'), 'info');
    return;
  }
  releasePeek();
  stopChorusing();
  audio.stopAll();
  showStudyNotes(dom.notesDialog, {
    api, el, formatMs,
    onDeletedNote(_id, clearedPending) {
      if (clearedPending && dom.statusMessage.textContent === t('notes.unconfirmed')) setStatus('');
    },
  });
}

function renderStage3Context() {
  const card = document.getElementById('deep-context-card');
  if (!card) return;
  // A transcript update may render a loading state between two lessons.
  // Keep the draft on this card only. Navigation mounts a fresh card.
  const previous = card.querySelector('#note-options');
  if (previous) {
    previous.savedRange = noteSelection();
    card.draft = previous;
  }
  card.replaceChildren();

  const seg = currentSegment();
  if (!seg) {
    card.appendChild(el('div', { className: 'muted-note', text: t('stage3.selectClipFirst') }));
    return;
  }
  const coach = currentLesson();
  if (!coach && (state.coach.key !== segKey() || state.coach.loading)) {
    card.append(el('div', { className: 'muted-note', text: t('stage3.analyzing') }));
    return;
  }
  const context = coach?.context;
  const sentence = context?.sentence || seg.text;
  const translation = coach?.translation || seg.translation;
  const phrases = [...(coach?.weak_forms || []), ...(coach?.contractions || [])];
  const neighbor = (side, text, boundary) => {
    const block = el('div', {
      className: 'context-neighbor', lang: text ? 'en' : null,
      dataset: { testid: 'deep-context-' + side, studyText: text ? true : null },
      text: text || (boundary && state.clip.transcript_complete !== false
        ? t(side === 'prev' ? 'stage3.clipStart' : 'stage3.clipEnd') : ''),
    });
    if (text) block.studySource = neighborSource(state.clip.segments, context, side);
    return block;
  };
  const keepSelection = event => event.preventDefault();
  card.append(
    el('div', { className: 'section-head' }, [
      el('h2', {
        className: 'section-title',
        text: t('stage3.segHeading', {
          id: String(state.segmentIdx + 1).padStart(2, '0'),
          start: formatMs(context?.start_ms ?? seg.original_start_ms),
          end: formatMs(context?.end_ms ?? seg.original_end_ms),
        }),
      }),
      el('div', { className: 'section-head-actions' }, [
        el('button', {
          type: 'button', className: 'btn', dataset: { testid: 'play-sentence' },
          onMousedown: keepSelection, onClick: () => audio.replay(), text: t('stage3.replayBtn'),
        }),
        el('button', {
          type: 'button', id: 'play-selection', className: 'btn', hidden: true,
          dataset: { testid: 'play-selection' }, text: t('stage3.playSelection'),
          onMousedown: keepSelection,
          onClick: () => {
            const passage = selectionWindow(context, state.clip?.words, noteSelection());
            if (passage) audio.replay(passage);
          },
        }),
        el('button', {
          type: 'button', id: 'save-note', className: 'btn btn-primary',
          dataset: { testid: 'save-note-btn' }, 'aria-keyshortcuts': 'Control+S Meta+S',
          onMousedown: keepSelection, onClick: saveStudyNote,
        }),
      ]),
    ]),
    neighbor('prev', context?.previous, state.segmentIdx === 0),
    el('div', {
      className: 'deep-active-text', lang: 'en', dataset: { testid: 'deep-segment-text' },
    }, buildHighlightedTextNodes(sentence, phrases)),
    neighbor('next', context?.next, state.segmentIdx === state.clip.segments.length - 1),
  );
  if (translation) card.append(el('div', { className: 'note-translation', dataset: { studyText: true }, text: translation }));
  const options = renderNoteOptions(translation);
  options.segmentKey = segKey();
  options.lessonKey = coach?.lesson_key;
  options.sentence = sentence;
  const draft = card.draft;
  card.draft = null;
  if (draft?.segmentKey === options.segmentKey) {
    options.querySelector('textarea').value = draft.querySelector('textarea').value;
    options.open = draft.open;
    if (draft.sentence === sentence) {
      const range = draft.savedRange;
      if (range?.source) {
        const blocks = card.querySelectorAll('.context-neighbor');
        if ([...blocks].some(b => b.studySource?.id === range.source.id && b.textContent === range.sentence)) {
          options.savedRange = range;
        }
      } else if (!range?.example || coach?.examples?.includes(range.sentence) ||
                 (options.lessonKey && draft.lessonKey === options.lessonKey &&
                  Array.from(document.querySelectorAll('.question-replies [data-study-text]'))
                    .some(answer => answer.textContent === range.sentence))) {
        options.savedRange = range;
      }
      const translated = options.querySelector('[name=translation]');
      if (translated) translated.checked = draft.querySelector('[name=translation]')?.checked ?? true;
      if (coach) options.querySelector('.note-extras').replaceWith(draft.querySelector('.note-extras'));
    }
  }
  card.append(options);
  if (card.saving) {
    options.inert = true;
    card.querySelector('#save-note').setAttribute('aria-busy', 'true');
  }
  syncTransportUi();
  updateSaveNoteButton();
}

function renderStage3Coach() {
  const grid = document.getElementById('deep-coach-grid');
  if (!grid) return;
  grid.replaceChildren();

  const coachState = state.coach;
  const data = coachState.key === segKey() ? coachState.data : null;
  const weakExplanations = [];
  const explanations = [];
  const modeLabel = translateCoachProvider(data?.mode || data?.provider || '');
  const wpmLabel = data?.estimated_wpm ? `${data.estimated_wpm} WPM` : '';

  // Panel 1: Weak Forms & Contractions
  const wfPanel = el('div', { className: 'panel' }, [
    el('div', { className: 'section-head' }, [
      el('h3', { className: 'section-title', text: t('stage3.weakFormsHeading') }),
      el('div', { className: 'blind-controls' }, [
        wpmLabel ? el('span', { className: 'pill', text: wpmLabel }) : null,
        modeLabel ? el('span', { className: 'pill', text: modeLabel }) : null,
      ]),
    ]),
  ]);

  const wfList = el('div', {
    className: 'chip-list',
    dataset: { testid: 'coach-weak-forms' },
  });

  if (coachState.loading) {
    wfList.appendChild(el('div', { className: 'muted-note mono', text: t('stage3.analyzing') }));
  } else if (coachState.error) {
    wfList.appendChild(
      el('div', { className: 'muted-note', text: t('stage3.coachUnavailable', { error: coachState.error }) })
    );
  } else if (data) {
    const wfNoteLookup = new Map();
    for (const n of data.notes || []) {
      const p = String(n?.phrase || '').toLowerCase();
      if (p && (n?.code || n?.explanation)) wfNoteLookup.set(p, n);
    }

    const renderedMap = new Map();
    for (const item of data.weak_forms || []) {
      const phrase = extractWeakFormPhrase(item);
      if (!phrase) continue;
      const key = phrase.toLowerCase();
      const ipa = extractWeakFormIpa(item);
      const noteObj = typeof item === 'object' && item && (item.code || item.explanation)
        ? item
        : wfNoteLookup.get(key);
      const detail = noteObj
        ? translateCoachNote(noteObj, phrase)
        : translateWeakFormFallback(phrase);
      renderedMap.set(key, { phrase, ipa, detail });
    }
    for (const c of data.contractions || []) {
      const phrase = extractWeakFormPhrase(c);
      if (!phrase) continue;
      const key = phrase.toLowerCase();
      const detail = translateCoachNote(c, phrase);
      const prev = renderedMap.get(key);
      const ipa = t('stage3.contractionTag');
      const reading = detail && prev?.ipa === ipa && prev.detail !== detail ? `${key}\0${detail}` : key;
      renderedMap.set(reading, {
        phrase,
        ipa,
        detail: detail || prev?.detail || '',
      });
    }
    const rendered = Array.from(renderedMap.values());

    if (rendered.length > 0) {
      for (const r of rendered) {
        if (r.detail) weakExplanations.push(`${r.phrase} · ${r.detail}`);
        wfList.appendChild(
          el('div', { className: 'weak-form-item' }, [
            el('div', { className: 'weak-form-head' }, [
              el('span', { className: 'weak-form-phrase', lang: 'en', text: r.phrase }),
              r.ipa ? el('span', { className: 'weak-form-ipa', text: r.ipa }) : null,
            ]),
            r.detail ? el('div', { className: 'weak-form-note', text: r.detail }) : null,
          ])
        );
      }
    } else {
      wfList.appendChild(el('div', { className: 'muted-note', text: t('stage3.noWeakForms') }));
    }
  } else {
    wfList.appendChild(el('div', { className: 'muted-note', text: t('stage3.noWeakForms') }));
  }
  wfPanel.appendChild(wfList);

  // Panel 2: Structure, Collocations, Chunks & Cadence
  const notesPanel = el('div', { className: 'panel' }, [
    el('h3', { className: 'section-title', text: t('stage3.notesHeading') }),
  ]);

  const notesBody = el('div', {
    className: 'chip-list',
    dataset: { testid: 'coach-notes' },
  });

  if (data) {
    if (data.summary) {
      explanations.push(data.summary);
      notesBody.appendChild(el('div', { className: 'coach-summary', text: data.summary }));
    }
    const items = data.ai_ready ? [] : [...(data.explanations || [])];
    if (data.ai_ready) explanations.push(...data.explanations.filter(Boolean), ...data.examples);
    for (const c of data.collocations || []) {
      items.push(
        typeof c === 'string'
          ? c
          : `${c.phrase || c.term || ''}: ${translateCoachNote(c) || c.note || c.explanation || c.zh || ''}`
      );
    }
    for (const ch of data.chunks || []) {
      items.push(
        typeof ch === 'string'
          ? ch
          : `${ch.phrase || ''}: ${translateCoachNote(ch) || ch.explanation || ch.note || ''}`
      );
    }
    for (const n of data.structure_notes || []) {
      items.push(typeof n === 'string' ? n : `${n.title || ''}: ${n.note || n.detail || ''}`);
    }
    for (const tip of translateCadenceItems(data)) {
      if (tip) items.push(tip);
    }
    if (items.length === 0 && Array.isArray(data.notes)) {
      for (const n of data.notes) {
        if (n?.phrase && (n?.code || n?.explanation)) {
          items.push(`${n.phrase}: ${translateCoachNote(n)}`);
        }
      }
    }
    if (items.length > 0) {
      explanations.push(...items);
      notesBody.appendChild(
        el(
          'ul',
          { className: 'coach-note-list' },
          items.map((txt) => el('li', { text: txt }))
        )
      );
    } else if (!data.summary) {
      notesBody.appendChild(el('div', { className: 'muted-note', text: t('stage3.noExtraNotes') }));
    }
  } else if (!coachState.loading) {
    notesBody.appendChild(el('div', { className: 'muted-note', text: t('stage3.selectSegmentNotes') }));
  }
  notesPanel.appendChild(notesBody);

  const extras = document.querySelector('#note-options .note-extras');
  if (data && extras) {
    // A locale switch changes labels but preserves the order of this report.
    // A new report can change the order, so match only unchanged content.
    const choice = (input, i, report) => {
      if (input.name === 'answer') {
        const { question, answer } = report.answers[input.value];
        return JSON.stringify([question, answer]);
      }
      return extras.report === data ? i : 'explanation:' + input.value;
    };
    const checked = new Set();
    extras.querySelectorAll('input').forEach((input, i) => {
      // The questions panel reattaches its own checked reply nodes after this refresh.
      if (input.checked && !input.reply) checked.add(choice(input, i, extras.report));
    });
    extras.replaceChildren(
      ...[...explanations, ...weakExplanations].map(text => includeOption('explanation', text, text)),
      ...(data.answers || []).map(({ question }, i) => includeOption('answer', i, question)),
    );
    extras.querySelectorAll('input').forEach((input, i) => {
      input.checked = checked.has(choice(input, i, data));
    });
    extras.report = data;
    for (const example of data.ai_ready ? [] : data.examples || []) {
      notesBody.append(el('p', { lang: 'en', dataset: { studyExample: true }, text: example }));
    }
    for (const { question, answer } of data.answers || []) {
      notesBody.append(el('p', {}, [
        el('strong', { text: question }), ' ',
        el('span', { dataset: { studyText: true }, text: answer }),
      ]));
    }
  }
  grid.append(wfPanel, notesPanel);
  for (const item of grid.querySelectorAll('.weak-form-phrase, .weak-form-note, .coach-summary, .coach-note-list li')) {
    item.dataset.studyText = 'true';
  }
  document.querySelector('.lesson-questions').sync(data, extras);
  onlineCoach.render();
}

function renderStage3Blindspots() {
  const panel = document.getElementById('deep-blindspot-panel');
  if (!panel) return;

  // Preserve current form values if user is mid-typing while blindspots refresh or locale toggles
  const prevKind = document.querySelector('[data-testid="blindspot-kind-select"]')?.value || 'weak_form';
  const prevPhrase = document.querySelector('[data-testid="blindspot-phrase-input"]')?.value || '';
  const prevNote = document.querySelector('[data-testid="blindspot-note-input"]')?.value || '';

  panel.replaceChildren();

  const seg = currentSegment();
  const segSpots = seg ? state.blindspots.filter((b) => Number(b.segment_id) === Number(seg.id)) : [];
  const visible = state.blindspotFilter === 'segment' ? segSpots : state.blindspots;

  const head = el('div', { className: 'section-head' }, [
    el('h3', {
      className: 'section-title',
      text: t('stage3.blindspotsHeading', { visible: visible.length, total: state.blindspots.length }),
    }),
    el('div', { className: 'blind-controls' }, [
      el('button', {
        type: 'button',
        className: `pill${state.blindspotFilter === 'segment' ? ' is-accent' : ''}`,
        onClick: () => {
          state.blindspotFilter = 'segment';
          renderStage3Blindspots();
        },
        text: t('stage3.filterSeg', { count: segSpots.length }),
      }),
      el('button', {
        type: 'button',
        className: `pill${state.blindspotFilter === 'clip' ? ' is-accent' : ''}`,
        onClick: () => {
          state.blindspotFilter = 'clip';
          renderStage3Blindspots();
        },
        text: t('stage3.filterClip', { count: state.blindspots.length }),
      }),
      el('button', {
        type: 'button',
        className: `pill${state.showRawMarkdown ? ' is-accent' : ''}`,
        dataset: { testid: 'blindspot-markdown-toggle' },
        onClick: async () => {
          state.showRawMarkdown = !state.showRawMarkdown;
          if (state.showRawMarkdown) {
            await refreshBlindspots();
          } else {
            renderStage3Blindspots();
          }
        },
        text: state.showRawMarkdown ? t('stage3.hideMarkdown') : t('stage3.showMarkdown'),
      }),
    ]),
  ]);

  // Inline Add Blind Spot Form
  const kindSelect = el(
    'select',
    {
      className: 'field-select mono',
      dataset: { testid: 'blindspot-kind-select' },
    },
    getBlindspotKindOptions().map((k) =>
      el('option', { value: k.value, selected: k.value === prevKind, text: k.label })
    )
  );
  const phraseInput = el('input', {
    type: 'text',
    className: 'field-input',
    dataset: { testid: 'blindspot-phrase-input' },
    placeholder: t('stage3.phrasePlaceholder'),
    value: prevPhrase,
  });
  const noteInput = el('input', {
    type: 'text',
    className: 'field-input',
    dataset: { testid: 'blindspot-note-input' },
    placeholder: t('stage3.notePlaceholder'),
    value: prevNote,
  });
  const form = el(
    'form',
    {
      className: 'blindspot-form',
      dataset: { testid: 'blindspot-form' },
      onSubmit: async (e) => {
        e.preventDefault();
        await handleAddBlindspot(kindSelect, phraseInput, noteInput);
      },
    },
    [
      kindSelect,
      phraseInput,
      noteInput,
      el('button', {
        type: 'submit',
        className: 'btn btn-primary',
        dataset: { testid: 'blindspot-submit-btn' },
        text: t('stage3.addBtn'),
      }),
    ]
  );

  // Blind Spot List
  const list = el('div', {
    className: 'blindspot-list',
    dataset: { testid: 'blindspot-list' },
  });

  if (visible.length === 0) {
    list.appendChild(
      el('div', {
        className: 'muted-note',
        text:
          state.blindspotFilter === 'segment'
            ? t('stage3.emptySegSpots')
            : t('stage3.emptyClipSpots'),
      })
    );
  } else {
    for (const bs of visible) {
      const bsId = bs.id || bs.bs_id;
      const kindNorm = String(bs.kind || 'blind_spot')
        .replace(/([a-z])([A-Z])/g, '$1_$2')
        .toLowerCase();
      const toneClass = kindNorm.includes('weak')
        ? 'is-orange'
        : kindNorm.includes('inflect') || kindNorm.includes('homo')
          ? 'is-amber'
          : 'is-red';
      const displayNote = bs.note ? translateAutoBlindspotNote(bs.note) : '';
      list.appendChild(
        el(
          'div',
          {
            className: 'blindspot-row',
            dataset: { blindspotId: bsId },
          },
          [
            el('span', { className: `pill ${toneClass}`, text: translateBlindspotKind(bs.kind) }),
            el('div', { className: 'blindspot-body' }, [
              el('div', { className: 'blindspot-phrase' }, [
                el('span', { text: bs.phrase || '' }),
                bs.segment_id != null
                  ? el('span', {
                      className: 'mono muted-note',
                      text: `  #${String(bs.segment_id).padStart(2, '0')}`,
                    })
                  : null,
              ]),
              displayNote ? el('div', { className: 'blindspot-note', text: displayNote }) : null,
            ]),
            bsId
              ? el('button', {
                  type: 'button',
                  className: 'blindspot-del mono',
                  dataset: { testid: `delete-blindspot-${bsId}` },
                  title: t('stage3.deleteTitle'),
                  onClick: () => handleDeleteBlindspot(bsId),
                  text: t('stage3.deleteBtn'),
                })
              : null,
          ]
        )
      );
    }
  }

  panel.append(head, form, list);

  if (state.showRawMarkdown) {
    panel.appendChild(
      el('pre', {
        className: 'markdown-drawer',
        dataset: { testid: 'blindspot-markdown-view' },
        text: state.blindspotsMarkdown || '# Blind Spots\n',
      })
    );
  }
}

async function handleAddBlindspot(kindSelect, phraseInput, noteInput) {
  if (state.selection?.loading) return;
  const seg = currentSegment();
  if (!state.activeClipId || !seg) return;
  const phrase = phraseInput.value.trim();
  const note = noteInput.value.trim();
  if (!phrase) {
    setStatus(t('status.enterPhrase'), 'info', 2200);
    phraseInput.focus();
    return;
  }

  const clipId = state.activeClipId;
  const kind = kindSelect.value;
  const normalized = (text) => text.trim().replace(/[A-Z]/g, (c) => c.toLowerCase());
  const prior = state.blindspots.find((b) => b.segment_id === seg.id &&
    b.kind.replace(/([a-z])([A-Z])/g, '$1_$2').toLowerCase() === kind &&
    normalized(b.phrase) === normalized(phrase));
  if (prior?.note && !note) {
    noteInput.value = prior.note;
    noteInput.focus();
    setStatus(t('status.blindspotKept', { phrase }));
    return;
  }
  if (prior?.note && prior.note !== note &&
      !window.confirm(t('stage3.replaceNote', { phrase, previous: prior.note, next: note }))) return;

  try {
    const res = await api.addBlindspot(clipId, {
      segment_id: seg.id,
      kind,
      phrase,
      note,
      expected_note: prior?.note,
    });
    if (state.activeClipId !== clipId) return;
    if (Array.isArray(res.blindspots)) {
      state.blindspots = res.blindspots;
      updateClipBlindspotCount(state.activeClipId, res.blindspots.length);
    }
    if (phraseInput.value.trim() === phrase && noteInput.value.trim() === note && kindSelect.value === kind) {
      phraseInput.value = '';
      noteInput.value = '';
    }
    if (typeof res.markdown === 'string') {
      state.blindspotsMarkdown = res.markdown;
      renderStage3Blindspots();
    } else {
      await refreshBlindspots();
    }
    setStatus(t('status.blindspotSaved', { phrase }), 'ok', 2200);
  } catch (err) {
    if (state.activeClipId !== clipId) return;
    if (err.status === 409) {
      await refreshBlindspots();
      if (state.activeClipId === clipId) setStatus(t('status.blindspotChanged'), 'error');
      return;
    }
    setStatus(t('status.saveFailed', { error: err.message }), 'error');
  }
}

async function handleDeleteBlindspot(bsId) {
  if (state.selection?.loading || !state.activeClipId || !bsId) return;
  try {
    const clipId = state.activeClipId;
    const res = await api.deleteBlindspot(clipId, bsId);
    if (state.activeClipId !== clipId) return;
    if (Array.isArray(res.blindspots)) {
      state.blindspots = res.blindspots;
      updateClipBlindspotCount(state.activeClipId, res.blindspots.length);
    }
    if (typeof res.markdown === 'string') {
      state.blindspotsMarkdown = res.markdown;
    } else {
      await refreshBlindspots();
    }
    renderStage3Blindspots();
    setStatus(t('status.blindspotDeleted'), 'info', 1800);
  } catch (err) {
    setStatus(t('status.deleteFailed', { error: err.message }), 'error');
  }
}

// --- Stage 4: Extreme Recitation ---
function getStage4CueDefs() {
  return [
    { level: 0, label: t('stage4.cueL0'), key: 'Alt+0' },
    { level: 1, label: t('stage4.cueL1'), key: 'Alt+1' },
    { level: 2, label: t('stage4.cueL2'), key: 'Alt+2' },
    { level: 3, label: t('stage4.cueL3'), key: 'Alt+3' },
  ];
}

function renderStage4() {
  const root = el('section', {
    className: 'stage-container stage-recite',
    dataset: { testid: 'stage-view-4' },
  });

  const cueDefs = getStage4CueDefs();

  const cueLadder = el(
    'div',
    { className: 'cue-ladder', dataset: { testid: 'cue-ladder' } },
    cueDefs.map((c) =>
      el(
        'button',
        {
          type: 'button',
          className: `cue-tab${state.cueLevel === c.level ? ' is-active' : ''}`,
          dataset: { testid: `cue-tab-${c.level}`, cueLevel: c.level },
          'aria-pressed': String(state.cueLevel === c.level),
          title: t('stage4.cueTabTitle', { label: c.label, key: c.key }),
          onClick: () => setCueLevel(c.level),
        },
        [el('span', { className: 'mono', text: c.label })]
      )
    )
  );

  const chorusingToggle = el('button', {
    type: 'button',
    className: `btn${state.chorusing.enabled ? ' btn-primary' : ''}`,
    id: 'chorusing-toggle',
    dataset: { testid: 'chorusing-toggle' },
    title: t('stage4.chorusingTitle'),
    onClick: () => toggleChorusing(),
    text: state.chorusing.enabled ? t('stage4.chorusingOn') : t('stage4.chorusingOff'),
  });

  const toolbar = el('div', { className: 'recite-toolbar' }, [cueLadder, chorusingToggle]);

  // Chorusing live countdown bar
  const chorusingBar = el(
    'div',
    {
      className: 'chorusing-bar mono',
      id: 'chorusing-bar',
      dataset: { testid: 'chorusing-countdown' },
      hidden: !state.chorusing.enabled,
    },
    [
      el('div', { className: 'chorusing-bar-head' }, [
        el('span', { id: 'chorusing-label', text: t('stage4.chorusingListening') }),
        el('span', { id: 'chorusing-gap-ratio', text: t('stage4.chorusingGapRatio') }),
      ]),
      el('div', { className: 'chorusing-track' }, [el('div', { className: 'chorusing-fill', id: 'chorusing-fill' })]),
    ]
  );

  // Recall Cue Display
  const cueBox = el('div', {
    className: 'cue-stage-box',
    id: 'cue-display',
    dataset: { testid: 'cue-display' },
  });

  // Recording, Instant Loopback & Dual Envelope + Fluency Panel
  const capturePanel = el('div', { className: 'recite-capture-panel' }, [
    el('div', { className: 'recite-capture-actions' }, [
      el('div', { className: 'recite-btn-group' }, [
        el('button', {
          type: 'button',
          className: 'btn btn-primary',
          id: 'record-btn',
          dataset: { testid: 'record-btn' },
          onClick: () => toggleRecording(),
          text: t('stage4.recStart'),
        }),
        el('button', {
          type: 'button',
          className: 'btn',
          id: 'playback-self-btn',
          dataset: { testid: 'playback-self-btn' },
          onClick: () => playSelfRecording(),
          text: t('stage4.playSelf'),
        }),
        el('button', {
          type: 'button',
          className: 'btn',
          id: 'play-native-btn',
          onClick: () => audio.replay(),
          text: t('stage4.playNative'),
        }),
      ]),
      el('div', { className: 'mic-controls' }, [
        el('label', { for: 'mic-input', id: 'mic-label' }),
        el('select', {
          id: 'mic-input',
          className: 'field-select',
          dataset: { testid: 'mic-input' },
          'aria-describedby': 'mic-feedback',
          onChange: (e) => selectMicInput(e.target.value),
        }),
        el('div', {
          id: 'mic-level',
          dataset: { testid: 'mic-level' },
          role: 'meter',
          'aria-valuemin': '0',
          'aria-valuemax': '100',
        }),
      ]),
      el('div', { id: 'mic-feedback', className: 'muted-note', role: 'status' }, [
        el('span', { id: 'mic-info' }),
        el('span', { id: 'mic-issue', dataset: { testid: 'mic-issue' } }),
      ]),
    ]),
    el('div', { className: 'envelope-grid' }, [
      el('div', { className: 'envelope-row' }, [
        el('span', { className: 'envelope-label mono', id: 'env-label-native', text: t('stage4.envNative') }),
        el('div', { className: 'envelope-canvas-box' }, [
          el('canvas', { dataset: { testid: 'envelope-native-canvas' } }),
        ]),
      ]),
      el('div', { className: 'envelope-row' }, [
        el('span', { className: 'envelope-label mono', id: 'env-label-yours', text: t('stage4.envYours') }),
        el('div', { className: 'envelope-canvas-box' }, [
          el('canvas', { dataset: { testid: 'envelope-user-canvas' } }),
        ]),
      ]),
    ]),
    el('div', { className: 'fluency-panel', id: 'fluency-panel' }),
  ]);

  root.append(toolbar, chorusingBar, cueBox, capturePanel);
  dom.stageViewport.appendChild(root);

  renderStage4CueBox();
  updateChorusingUi();
  updateStage4RecControls();
  renderStage4Fluency();
}

function refreshStage4I18nInPlace() {
  // Updates Stage 4 labels in place so dual canvases, audio playback, chorusing, and user recordings remain untouched.
  for (const c of getStage4CueDefs()) {
    const btn = document.querySelector(`[data-testid="cue-tab-${c.level}"]`);
    if (btn) {
      btn.title = t('stage4.cueTabTitle', { label: c.label, key: c.key });
      const span = btn.querySelector('span');
      if (span) span.textContent = c.label;
    }
  }
  const chorusingToggle = document.getElementById('chorusing-toggle');
  if (chorusingToggle) chorusingToggle.title = t('stage4.chorusingTitle');
  const gapRatio = document.getElementById('chorusing-gap-ratio');
  if (gapRatio) gapRatio.textContent = t('stage4.chorusingGapRatio');
  const playNative = document.getElementById('play-native-btn');
  if (playNative) playNative.textContent = t('stage4.playNative');
  const envNative = document.getElementById('env-label-native');
  if (envNative) envNative.textContent = t('stage4.envNative');
  const envYours = document.getElementById('env-label-yours');
  if (envYours) envYours.textContent = t('stage4.envYours');

  renderStage4CueBox();
  updateChorusingUi();
  updateStage4RecControls();
  renderStage4Fluency();
}

function renderStage4CueBox() {
  const box = document.getElementById('cue-display');
  if (!box) return;
  box.replaceChildren();

  const cueState = state.cues;
  const data = cueState.key === segKey() ? cueState.data : null;

  if (cueState.loading) {
    box.appendChild(el('div', { className: 'cue-text is-blind', text: t('stage4.cuesLoading') }));
    return;
  }
  if (cueState.error) {
    box.appendChild(
      el('div', { className: 'cue-text is-blind', text: t('stage4.cuesError', { error: cueState.error }) })
    );
    return;
  }
  if (!data) {
    box.appendChild(el('div', { className: 'cue-text is-blind', text: t('stage4.cuesEmpty') }));
    return;
  }

  let content = '';
  let cls = 'cue-text';
  if (state.cueLevel === 0) {
    content = data.l0_full || currentSegment()?.text || '';
  } else if (state.cueLevel === 1) {
    content = data.l1_content_only || data.l1_function_cloze || '';
    cls += ' is-mono';
  } else if (state.cueLevel === 2) {
    const rawL2 = data.l2_keywords || data.l2_anchor_keywords || data.keywords || '';
    content = Array.isArray(rawL2) ? rawL2.join('  ·  ') : rawL2;
    cls += ' is-mono';
  } else {
    content = data.l3_blind || data.l3_blind_prompt || t('stage4.l3BlindPrompt');
    cls += ' is-blind';
  }

  box.appendChild(el('div', { className: cls, lang: state.cueLevel < 3 ? 'en' : null, text: content }));

  // Show weak-form chips only in L0 (Full Chorusing); never leak masked glue words in L1..L3
  const wf = Array.isArray(data.weak_forms) ? data.weak_forms : [];
  if (state.cueLevel === 0) {
    const notes = Array.isArray(data.phonetic_notes) ? data.phonetic_notes : [];
    if (wf.length > 0 || notes.length > 0) {
      const strip = el('div', { className: 'accepted-notes' });
      for (const w of wf.slice(0, 6)) {
        const phrase = extractWeakFormPhrase(w);
        if (phrase) strip.appendChild(el('span', { className: 'pill is-orange', text: phrase }));
      }
      for (const n of notes.slice(0, 3)) {
        const txt = typeof n === 'string' ? n : n.note || n.phrase || '';
        if (txt) strip.appendChild(el('span', { className: 'pill', text: txt }));
      }
      if (strip.childNodes.length > 0) box.appendChild(strip);
    }
  } else if (state.cueLevel === 1 && wf.length > 0) {
    box.appendChild(
      el('div', { className: 'accepted-notes' }, [
        el('span', { className: 'pill', text: t('stage4.l1MaskedBadge', { count: wf.length }) }),
      ])
    );
  }
}

function updateChorusingUi() {
  const btn = document.getElementById('chorusing-toggle');
  const bar = document.getElementById('chorusing-bar');
  const fill = document.getElementById('chorusing-fill');
  const label = document.getElementById('chorusing-label');
  if (btn) {
    btn.classList.toggle('btn-primary', state.chorusing.enabled);
    btn.textContent = state.chorusing.enabled ? t('stage4.chorusingOn') : t('stage4.chorusingOff');
  }
  if (bar) {
    bar.hidden = !state.chorusing.enabled;
  }
  if (label && state.chorusing.enabled && state.chorusing.phase !== 'gap') {
    label.textContent = t('stage4.chorusingListening');
    if (fill) fill.style.width = '0%';
  }
  updateShellHeaderAndTelemetry();
}

function updateMicInput() {
  const input = document.getElementById('mic-input');
  if (!input) return;

  const { devices, selected, missing, activeLabel, level, issue } = micInputState();
  const meter = document.getElementById('mic-level');
  const percent = String(Math.round(level * 100));
  if (meter.getAttribute('aria-valuenow') !== percent) {
    meter.setAttribute('aria-valuenow', percent);
    meter.style.setProperty('--level', percent + '%');
  }

  const choices = [{ id: '', label: t('stage4.micDefault') }, ...devices];
  if (selected && !devices.some((device) => device.id === selected)) {
    choices.push({ id: selected, label: t(missing ? 'stage4.micOffline' : 'stage4.micSaved') });
  }
  const options = input.options;
  if (
    options.length !== choices.length ||
    choices.some(({ id, label }, i) => options[i].value !== id || options[i].textContent !== label)
  ) {
    input.replaceChildren(...choices.map(({ id, label }) => new Option(label, id)));
  }
  if (input.value !== selected) input.value = selected;
  const title = input.selectedOptions[0].textContent;
  if (input.title !== title) input.title = title;

  const problem = issue || (missing ? 'offline' : '');
  let info = '';
  if (activeLabel) info = t('stage4.micActive', { device: activeLabel });
  else if (!problem && !devices.length) info = t('stage4.micPermission');
  const infoEl = document.getElementById('mic-info');
  const issueEl = document.getElementById('mic-issue');
  const message = problem ? t(`stage4.micIssue.${problem}`) : '';
  if (infoEl.textContent !== info) infoEl.textContent = info;
  if (issueEl.textContent !== message) issueEl.textContent = message;
}

function updateStage4RecControls() {
  const micLabel = document.getElementById('mic-label');
  const meter = document.getElementById('mic-level');
  if (micLabel) micLabel.textContent = t('stage4.micLabel');
  if (meter) {
    meter.title = t('stage4.micLevel');
    meter.setAttribute('aria-label', meter.title);
  }
  updateMicInput();
  const recBtn = document.getElementById('record-btn');
  const playSelfBtn = document.getElementById('playback-self-btn');
  const rec = state.recording;
  if (recBtn) {
    recBtn.className = 'btn';
    if (rec.status === 'recording') {
      recBtn.classList.add('btn-danger-active');
      recBtn.textContent = t('stage4.recStop');
    } else if (rec.status === 'analyzing') {
      recBtn.textContent = t('stage4.recAnalyzing');
    } else {
      recBtn.classList.add('btn-primary');
      recBtn.textContent = t('stage4.recStart');
    }
  }
  if (playSelfBtn) {
    playSelfBtn.classList.toggle('btn-primary', rec.playingSelf);
    playSelfBtn.textContent = rec.playingSelf ? t('stage4.playingSelf') : t('stage4.playSelf');
  }
  updateShellHeaderAndTelemetry();
}

function renderStage4Fluency() {
  const panel = document.getElementById('fluency-panel');
  if (!panel) return;
  panel.replaceChildren();

  const rec = state.recording;
  if (rec.status === 'analyzing') {
    panel.appendChild(el('div', { className: 'muted-note mono', text: t('stage4.fluencyAnalyzing') }));
    return;
  }
  if (!rec.fluency) {
    panel.appendChild(
      el('div', {
        className: 'muted-note mono',
        dataset: { testid: 'fluency-verdict' },
        text: t('stage4.fluencyIdle'),
      })
    );
    return;
  }

  const f = rec.fluency;
  const verdict = el('span', {
    className: `pill ${f.passed ? 'is-green' : 'is-red'}`,
    dataset: { testid: 'fluency-verdict' },
    text: f.passed ? t('stage4.fluencyPass') : t('stage4.fluencyFail'),
  });

  const metrics = el(
    'div',
    { className: 'fluency-metrics mono', dataset: { testid: 'fluency-metrics' } },
    [
      el('span', { className: 'fluency-metric' }, [
        t('stage4.metricPace'),
        el('strong', { text: `${Number(f.pace_ratio || 0).toFixed(2)}x` }),
      ]),
      el('span', { className: 'fluency-metric' }, [
        t('stage4.metricArticulation'),
        el('strong', {
          text: t('stage4.metricArticulationRef', {
            hyp: Math.round((Number(f.hyp_articulation_ratio) || 0) * 100),
            ref: Math.round((Number(f.ref_articulation_ratio) || 0) * 100),
          }),
        }),
      ]),
      el('span', { className: 'fluency-metric' }, [
        t('stage4.metricDtw'),
        el('strong', { text: Number(f.rhythm_dtw || 0).toFixed(3) }),
      ]),
      el('span', { className: 'fluency-metric' }, [
        t('stage4.metricStalls'),
        el('strong', { text: `+${f.extra_stalls ?? 0}` }),
      ]),
    ]
  );

  panel.appendChild(el('div', { className: 'fluency-head' }, [verdict, metrics]));

  const translatedFlags = translateFluencyFlags(f);
  if (translatedFlags.length > 0) {
    panel.appendChild(
      el(
        'div',
        { className: 'fluency-flags', dataset: { testid: 'fluency-flags' } },
        translatedFlags.map((flag) =>
          el('span', { className: `pill is-${flag.severity}`, text: flag.text })
        )
      )
    );
  } else {
    panel.appendChild(
      el('div', { className: 'fluency-flags', dataset: { testid: 'fluency-flags' } }, [
        el('span', { className: 'pill is-green', text: t('stage4.fluencyClean') }),
      ])
    );
  }
}

// ============================================================================
// Fuzzy Command Palette (Ctrl+K — Full Bilingual Search)
// ============================================================================
function buildPaletteCommands() {
  const modeLabel =
    state.dictationMode === 'cloze' ? t('palette.cmd.modeCloze') : t('palette.cmd.modeFull');
  const cmds = [
    {
      id: 'stage-1',
      group: t('palette.group.stage'),
      label: t('palette.cmd.stage1'),
      shortcut: 'Ctrl+1',
      searchTerms: 'stage 1 select clip 阶段 1 选片 精学片段 选择',
      run: () => setStage(1),
    },
    {
      id: 'stage-2',
      group: t('palette.group.stage'),
      label: t('palette.cmd.stage2'),
      shortcut: 'Ctrl+2',
      searchTerms: 'stage 2 blind dictation 阶段 2 盲听 盲听听写 听写',
      run: () => setStage(2),
    },
    {
      id: 'stage-3',
      group: t('palette.group.stage'),
      label: t('palette.cmd.stage3'),
      shortcut: 'Ctrl+3',
      searchTerms: 'stage 3 deep understanding coach weak form 阶段 3 精解 深度理解 弱读 盲点',
      run: () => setStage(3),
    },
    {
      id: 'stage-4',
      group: t('palette.group.stage'),
      label: t('palette.cmd.stage4'),
      shortcut: 'Ctrl+4',
      searchTerms: 'stage 4 extreme recitation recite chorusing 阶段 4 背诵 极限背诵 齐声跟读',
      run: () => setStage(4),
    },
    {
      id: 'study-notes',
      group: t('palette.group.nav'),
      label: t('notes.title'),
      searchTerms: 'study notes review 学习笔记 复习',
      run: openStudyNotes,
    },
    {
      id: 'import-youtube',
      group: t('palette.group.clip'),
      label: t('palette.cmd.importYoutube'),
      shortcut: '',
      searchTerms: 'youtube import url video 导入 油管 链接 视频',
      run: () => openYoutubeImportPanel(),
    },
    {
      id: 'toggle-locale',
      group: t('palette.group.lang'),
      label: t('palette.cmd.toggleLocale'),
      shortcut: getLocale() === 'zh' ? '中文' : 'EN',
      searchTerms: 'language lang locale switch chinese english bilingual 语言 切换 中文 英文 双语 中 en',
      run: () => handleLocaleToggle(),
    },
    {
      id: 'replay',
      group: t('palette.group.audio'),
      label: t('palette.cmd.replay'),
      shortcut: 'Tab',
      searchTerms: 'audio replay current segment 音频 重播 当前句段 再听',
      run: () => audio.replay(),
    },
    {
      id: 'play-pause',
      group: t('palette.group.audio'),
      label: t('palette.cmd.playPause'),
      shortcut: 'Ctrl+Space',
      searchTerms: 'audio play pause toggle 音频 播放 暂停',
      run: () => audio.togglePlayPause(),
    },
    {
      id: 'rewind',
      group: t('palette.group.audio'),
      label: t('palette.cmd.rewind'),
      shortcut: 'Alt+[',
      searchTerms: 'audio rewind back 1.5s 音频 回退 倒退 1.5 秒',
      run: () => audio.rewind(1.5),
    },
    {
      id: 'next-seg',
      group: t('palette.group.nav'),
      label: t('palette.cmd.nextSeg'),
      shortcut: 'Alt+→',
      searchTerms: 'nav next segment 导航 下一句 下一句段 切句',
      run: () => goToSegment(state.segmentIdx + 1, { autoPlay: false }),
    },
    {
      id: 'prev-seg',
      group: t('palette.group.nav'),
      label: t('palette.cmd.prevSeg'),
      shortcut: 'Alt+←',
      searchTerms: 'nav previous prev segment 导航 上一句 上一句段 切句',
      run: () => goToSegment(state.segmentIdx - 1, { autoPlay: false }),
    },
    {
      id: 'toggle-cloze',
      group: t('palette.group.blind'),
      label: t('palette.cmd.toggleCloze', { mode: modeLabel }),
      shortcut: '',
      searchTerms: 'blind dictation toggle full cloze mode 盲听 切换 模式 整句 填空 完形',
      run: async () => {
        if (state.stage !== 2) await setStage(2);
        toggleDictationMode();
      },
    },
    {
      id: 'unlock-text',
      group: t('palette.group.blind'),
      label: t('palette.cmd.unlockText'),
      shortcut: 'Alt+U',
      searchTerms: 'blind spoiler guard unlock hide segment text 盲听 解锁 遮蔽 防剧透 原文',
      run: async () => {
        if (state.stage !== 2) await setStage(2);
        await toggleUnlockCurrentSegment();
      },
    },
    {
      id: 'view-md',
      group: t('palette.group.deep'),
      label: t('palette.cmd.viewMd'),
      shortcut: '',
      searchTerms: 'deep inspect raw blindspots.md markdown blind spot 精解 盲点 查看 原文',
      run: async () => {
        state.showRawMarkdown = true;
        await setStage(3);
        refreshBlindspots();
        renderStage3Blindspots();
      },
    },
    {
      id: 'chorusing',
      group: t('palette.group.recite'),
      label: t('palette.cmd.chorusing'),
      shortcut: 'Alt+C',
      searchTerms: 'recite toggle chorusing loop mode shadow 背诵 齐声跟读 循环 跟读',
      run: async () => {
        if (state.stage !== 4) await setStage(4);
        await toggleChorusing();
      },
    },
    {
      id: 'record',
      group: t('palette.group.recite'),
      label: t('palette.cmd.record'),
      shortcut: 'Alt+R',
      searchTerms: 'recite start stop mic recording fluency 背诵 开始 停止 录音 麦克风 流利度',
      run: async () => {
        if (state.stage !== 4) await setStage(4);
        await toggleRecording();
      },
    },
    {
      id: 'play-self',
      group: t('palette.group.recite'),
      label: t('palette.cmd.playSelf'),
      shortcut: 'Alt+M',
      searchTerms: 'recite play self recording yours loopback 背诵 回放 自录 我的录音',
      run: async () => {
        if (state.stage !== 4) await setStage(4);
        await playSelfRecording();
      },
    },
  ];

  for (const s of SPEEDS) {
    const formatted = s.toFixed(1);
    cmds.push({
      id: `speed-${s}`,
      group: t('palette.group.speed'),
      label: t('palette.cmd.setSpeed', { speed: formatted }),
      shortcut: Math.abs(s - state.speed) < 0.01 ? t('palette.activeTag') : '',
      searchTerms: `speed playback rate ${formatted}x ${formatted} 语速 播放速度 倍速`,
      run: () => setSpeed(s),
    });
  }

  for (const c of state.clips) {
    cmds.push({
      id: `clip-${c.id}`,
      group: t('palette.group.clip'),
      label: t('palette.cmd.jumpClip', { title: state.session.title(c) }),
      shortcut: c.id === state.activeClipId ? t('palette.activeTag') : '',
      searchTerms: `clip jump select 片段 精学片段 跳转 切换 ${state.session.title(c)} ${c.title || ''} ${c.id} ${c.source || ''}`,
      run: () => selectClip(c.id),
    });
  }

  return cmds;
}

function fuzzyScore(text, query) {
  const q = query.trim().toLowerCase();
  if (!q) return 1;
  const hay = text.toLowerCase();
  const idx = hay.indexOf(q);
  if (idx !== -1) return 100 - idx;
  let qi = 0;
  let score = 0;
  for (let i = 0; i < hay.length && qi < q.length; i++) {
    if (hay[i] === q[qi]) {
      score += 2;
      qi++;
    }
  }
  return qi === q.length ? score : 0;
}

function getFilteredCommands() {
  const q = state.palette.query;
  const all = buildPaletteCommands();
  if (!q.trim()) return all;
  return all
    .map((c) => ({
      c,
      score: fuzzyScore(`${c.group} ${c.label} ${c.shortcut} ${c.searchTerms || ''}`, q),
    }))
    .filter((x) => x.score > 0)
    .sort((a, b) => b.score - a.score)
    .map((x) => x.c);
}

function openPalette() {
  hideTranslation();
  releasePeek(true);
  state.palette.open = true;
  state.palette.query = '';
  state.palette.previousFocus = document.activeElement;
  dom.app.inert = true;
  dom.paletteBackdrop.hidden = false;
  dom.paletteInput.setAttribute('aria-expanded', 'true');
  dom.paletteInput.value = '';
  renderPaletteList();
  dom.paletteInput.focus();
}

function closePalette() {
  if (!state.palette.open) return;
  state.palette.open = false;
  dom.paletteInput.setAttribute('aria-expanded', 'false');
  dom.paletteInput.removeAttribute('aria-activedescendant');
  dom.paletteBackdrop.hidden = true;
  dom.app.inert = false;
  if (state.stage === 2) {
    focusDictationInput();
  } else if (state.palette.previousFocus && typeof state.palette.previousFocus.focus === 'function') {
    state.palette.previousFocus.focus();
  }
}

function highlightCommand(item, scroll = true) {
  const previous = dom.paletteList.querySelector('.is-active');
  if (previous !== item) {
    previous?.classList.remove('is-active');
    previous?.setAttribute('aria-selected', 'false');
    item.classList.add('is-active');
    item.setAttribute('aria-selected', 'true');
    dom.paletteInput.setAttribute('aria-activedescendant', item.id);
  }
  if (scroll) item.scrollIntoView({ block: 'nearest' });
}

function syncPaletteTransport() {
  const waiting = Boolean(pendingClipOpen());
  const canStop = {
    replay: false, rewind: false, 'play-self': false, 'next-seg': false, 'prev-seg': false,
    'play-pause': audio.wantsPlayback, record: state.recording.status === 'recording',
    chorusing: state.chorusing.enabled,
  };
  for (const [id, stopping] of Object.entries(canStop)) {
    const item = dom.paletteList.querySelector(`[data-command-id="${id}"]`);
    item?.setAttribute('aria-disabled', String(waiting && !stopping));
  }
}

function renderPaletteList() {
  const list = getFilteredCommands();
  dom.paletteInput.removeAttribute('aria-activedescendant');
  dom.paletteList.replaceChildren();

  if (list.length === 0) {
    dom.paletteList.appendChild(el('div', { className: 'palette-empty mono', text: t('palette.empty') }));
    return;
  }

  list.forEach((cmd, idx) => {
    dom.paletteList.appendChild(
      el(
        'button',
        {
          type: 'button',
          role: 'option', id: 'cmd-option-' + idx, tabindex: '-1',
          'aria-selected': 'false',
          className: 'palette-item',
          dataset: { commandId: cmd.id },
          onMousedown: event => event.preventDefault(),
          onMousemove: event => highlightCommand(event.currentTarget, false),
          onClick: event => {
            if (event.currentTarget.getAttribute('aria-disabled') !== 'true') executePaletteCommand(cmd);
          },
        },
        [
          el('span', { className: 'palette-item-left' }, [
            el('span', { className: 'palette-item-group mono', text: cmd.group }),
            el('span', { className: 'palette-item-label', text: cmd.label }),
          ]),
          cmd.shortcut ? el('kbd', { text: cmd.shortcut }) : null,
        ]
      )
    );
  });
  syncPaletteTransport();
  highlightCommand(dom.paletteList.firstElementChild);
}

function executePaletteCommand(cmd) {
  closePalette();
  if (cmd && typeof cmd.run === 'function') {
    Promise.resolve(cmd.run()).catch((err) => setStatus(err.message, 'error'));
  }
}

// ============================================================================
// Shell Controls & Global Conflict-Free Keyboard Map
// ============================================================================
function bindShellEvents() {
  window.addEventListener('storage', refreshDictation);
  window.addEventListener('focus', refreshDictation);
  window.addEventListener('pagehide', () => state.session.flushDrafts());
  document.getElementById('transcription').addEventListener('click', resumeTranscript);
  if (!supportsFieldSizing) {
    window.addEventListener('resize', () => autoResizeTextarea(document.getElementById('dictation-input')));
  }

  // Keep the current selection when switching themes in the middle of a draft.
  dom.themeControls.addEventListener('mousedown', (event) => {
    if (document.activeElement.matches('input, textarea, [contenteditable]')) event.preventDefault();
  });
  dom.theme.addEventListener('click', (event) => {
    window.moraTheme.set(window.moraTheme.resolved === 'dark' ? 'light' : 'dark');
    if (event.detail > 0) restoreStudyFocus(dom.theme);
  });
  dom.themeSystem.addEventListener('click', (event) => {
    window.moraTheme.set(window.moraTheme.mode === 'system' ? window.moraTheme.resolved : 'system');
    if (event.detail > 0) restoreStudyFocus(dom.themeSystem);
  });
  window.addEventListener('themechange', syncThemeControls);
  refreshWaveColors();
  window.addEventListener('themechange', refreshWaveColors);
  window.matchMedia('(forced-colors: active)').addEventListener('change', refreshWaveColors);

  const applyReadingSize = () => {
    document.documentElement.dataset.reading = dom.readingSize.value;
    autoResizeTextarea(document.getElementById('dictation-input'));
  };
  try {
    const saved = localStorage.getItem('mora.readingSize');
    if (Array.from(dom.readingSize.options).some((opt) => opt.value === saved)) {
      dom.readingSize.value = saved;
    }
  } catch { /* Storage can be disabled in a local webview. */ }
  applyReadingSize();
  dom.readingSize.addEventListener('change', () => {
    applyReadingSize();
    try {
      localStorage.setItem('mora.readingSize', dom.readingSize.value);
    } catch { /* Keep the selection for this window. */ }
    restoreStudyFocus(dom.readingSize);
  });

  function restoreStudyFocus(target) {
    if (document.activeElement !== target) return;
    if (state.stage === 2) {
      // The textarea retains its draft and selection while the menu is open.
      focusDictationInput();
    } else if (state.stage === 1) {
      const clip = dom.stageViewport.querySelector('.clip-row.is-selected');
      if (clip) clip.focus();
      else target.blur();
    }
  }

  dom.clipBadge.addEventListener('click', () => setStage(1));
  dom.stageTabs.forEach((btn) => {
    btn.addEventListener('click', () => setStage(Number(btn.dataset.stage)));
  });

  dom.speedDownBtn.addEventListener('click', () => stepSpeed(-1));
  dom.speedUpBtn.addEventListener('click', () => stepSpeed(1));
  dom.speedPill.addEventListener('click', () => {
    const idx = SPEEDS.findIndex((s) => Math.abs(s - state.speed) < 0.01);
    setSpeed(SPEEDS[(idx + 1) % SPEEDS.length]);
  });
  if (dom.localeToggle) {
    // Prevent mousedown focus theft so clicking 中 / EN mid-dictation keeps #dictation-input focus & selection intact!
    dom.localeToggle.addEventListener('mousedown', (ev) => ev.preventDefault());
    dom.localeToggle.addEventListener('click', () => handleLocaleToggle());
  }
  document.addEventListener('selectionchange', updateSaveNoteButton);
  dom.openNotes.addEventListener('click', openStudyNotes);
  dom.notesDialog.addEventListener('close', () => {
    if (state.stage === 2) focusDictationInput();
  });
  dom.cmdTrigger.addEventListener('click', () => (state.palette.open ? closePalette() : openPalette()));

  dom.completion.addEventListener('change', changeProgress);
  dom.playToggleBtn.addEventListener('click', () => audio.togglePlayPause());
  dom.prevSegBtn.addEventListener('click', () => goToSegment(state.segmentIdx - 1));
  dom.nextSegBtn.addEventListener('click', () => goToSegment(state.segmentIdx + 1));

  // Waveform click/hover seek
  const ratioFromPointer = (ev) => {
    const rect = dom.waveformWrap.getBoundingClientRect();
    return Math.max(0, Math.min(1, (ev.clientX - rect.left) / Math.max(1, rect.width)));
  };

  dom.waveformWrap.addEventListener('pointermove', (ev) => {
    state.hoverWaveformRatio = ratioFromPointer(ev);
  });
  dom.waveformWrap.addEventListener('pointerleave', () => {
    state.hoverWaveformRatio = null;
  });
  dom.waveformWrap.addEventListener('pointerdown', (ev) => {
    const ratio = ratioFromPointer(ev);
    if (state.stage === 1 && state.clip && state.clip.duration_ms > 0) {
      const targetMs = Math.min(state.clip.duration_ms - 1, Math.floor(ratio * state.clip.duration_ms));
      seekPreview(targetMs);
      return;
    }
    audio.seekRatio(ratio);
    if (state.stage === 2) focusDictationInput();
  });

  // Command Palette events
  dom.paletteBackdrop.addEventListener('click', (ev) => {
    if (ev.target === dom.paletteBackdrop) closePalette();
  });
  dom.paletteInput.addEventListener('input', (ev) => {
    state.palette.query = ev.target.value;
    renderPaletteList();
  });
  dom.paletteInput.addEventListener('keydown', (ev) => {
    if (ev.isComposing || ev.keyCode === 229) return;
    if (!['ArrowDown', 'ArrowUp', 'Enter'].includes(ev.key)) return;
    ev.preventDefault();
    const active = dom.paletteList.querySelector('.is-active');
    if (!active) return;
    if (ev.key === 'Enter') return active.click();
    highlightCommand(ev.key === 'ArrowDown'
      ? active.nextElementSibling || dom.paletteList.firstElementChild
      : active.previousElementSibling || dom.paletteList.lastElementChild);
  });

  // Zero-leakage safety: always clear peek on window blur or tab hidden
  window.addEventListener('blur', () => { releasePeek(); hideTranslation(); });
  window.addEventListener('pagehide', hideTranslation);
  window.addEventListener('pagehide', cancelRecording);
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) {
      void refreshMicInputs();
      return;
    }
    releasePeek();
    hideTranslation();
    if (isCapturingAudio()) cancelRecording();
  });
}

function bindGlobalKeyboard() {
  // A command can close the palette and put focus back on a destructive
  // button. Block repeats of that same Enter before the restored target runs.
  let paletteEnter = false;
  window.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter' || e.isComposing || e.keyCode === 229) return;
    if (!e.repeat) paletteEnter = state.palette.open || e.target === dom.cmdTrigger;
    else if (paletteEnter || state.palette.open) {
      e.preventDefault();
      e.stopPropagation();
    }
  }, true);

  window.addEventListener('keydown', (e) => {
    // Chinese/Japanese IME safety: never intercept while composing!
    if (e.isComposing || e.keyCode === 229 || dom.notesDialog.open || dom.settings.open) return;
    if (e.target === dom.openNotes && ['Enter', 'Tab'].includes(e.key)) return;
    // The conflict actions must be reachable from the editor before replay takes Tab.
    if (e.key === 'Tab' && (e.target.draft?.other != null || e.target.closest?.('#draft-conflict, #diff-output'))) return;

    const ctrlOrMeta = e.ctrlKey || e.metaKey;

    // Ctrl+K: Command Palette toggle
    if (ctrlOrMeta && !e.altKey && e.code === 'KeyK') {
      e.preventDefault();
      if (e.repeat) return;
      if (state.palette.open) closePalette();
      else openPalette();
      return;
    }

    if (state.palette.open) {
      // The combobox owns focus. Tab in either direction must never reach a background action.
      if (e.key === 'Tab' && !ctrlOrMeta && !e.altKey) {
        e.preventDefault();
        dom.paletteInput.focus();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        closePalette();
      }
      return;
    }

    if (e.target.tagName === 'SELECT' && e.altKey && ['Alt', 'ArrowDown', 'ArrowUp'].includes(e.key)) return;

    // Escape: cancel peek, close raw markdown drawer, or close idle import panel
    if (e.key === 'Escape') {
      hideTranslation();
      if (state.spoiler.mode === 'peeking') {
        e.preventDefault();
        releasePeek();
        return;
      }
      if (state.stage === 3 && state.showRawMarkdown) {
        e.preventDefault();
        state.showRawMarkdown = false;
        renderStage3Blindspots();
        return;
      }
      if (state.stage === 1 && state.ytImport.open && !isYtImportRunning()) {
        e.preventDefault();
        closeYoutubeImportPanel();
        return;
      }
    }

    if (state.stage === 3 && ctrlOrMeta && !e.altKey && !e.shiftKey && e.code === 'KeyS') {
      // Editing this note (including highlighting its comment) keeps the
      // pinned lesson selection. Other editors own their own shortcuts.
      if (!e.target.closest('#note-options')) {
        if (e.target.closest('input, textarea, select, [contenteditable]')) return;
        if (!window.getSelection().isCollapsed && noteSelection() === '') return;
      }
      e.preventDefault();
      if (!e.repeat) saveStudyNote();
      return;
    }

    // Ctrl+1..4: Switch Study Stage
    if (ctrlOrMeta && !e.altKey && !e.shiftKey && ['1', '2', '3', '4'].includes(e.key)) {
      e.preventDefault();
      setStage(Number(e.key));
      return;
    }

    // Ctrl+- / Ctrl+=: Step playback speed
    if (ctrlOrMeta && !e.altKey && (e.key === '-' || e.key === '_' || e.code === 'Minus')) {
      e.preventDefault();
      stepSpeed(-1);
      return;
    }
    if (ctrlOrMeta && !e.altKey && (e.key === '=' || e.key === '+' || e.code === 'Equal')) {
      e.preventDefault();
      stepSpeed(1);
      return;
    }

    // Ctrl+Space: Play / Pause toggle
    if (ctrlOrMeta && !e.altKey && e.code === 'Space') {
      e.preventDefault();
      audio.togglePlayPause();
      return;
    }

    // Keep Tab navigation on controls. After replay from the page, Tab can advance again.
    if (e.key === 'Tab' && !ctrlOrMeta && !e.altKey && !e.shiftKey) {
      const idlePage = state.stage >= 2 && e.target === document.body;
      // Dragging across a sentence leaves focus on the body. Tab should
      // continue from that selection into the note controls without replay.
      if (idlePage && state.stage === 3 && lessonSelection() !== '') return;
      if (e.target.id === 'dictation-input' || idlePage) {
        e.preventDefault();
        audio.replay();
        if (idlePage) dom.playToggleBtn.focus();
        return;
      }
    }

    // Alt-modified commands (segment nav, rewind, unlock, peek, recitation)
    if (e.altKey && !ctrlOrMeta) {
      // Bare Alt keydown -> Stage 2 ephemeral peek (starts at L1)
      if (e.key === 'Alt') {
        if (state.stage === 2) {
          e.preventDefault();
          if (!e.repeat && !state.altHeld) {
            state.altHeld = true;
            if (state.spoiler.mode === 'hidden') {
              requestPeek(1);
            }
          }
        }
        return;
      }

      // Alt+ArrowLeft / Alt+ArrowRight: Prev / Next Segment (immediately hides peek!)
      if (e.key === 'ArrowLeft') {
        e.preventDefault();
        releasePeek(true);
        goToSegment(state.segmentIdx - 1, { autoPlay: audio.isPlaying });
        return;
      }
      if (e.key === 'ArrowRight') {
        e.preventDefault();
        releasePeek(true);
        goToSegment(state.segmentIdx + 1, { autoPlay: audio.isPlaying });
        return;
      }

      // Alt+[: Rewind 1.5s within current segment and play
      if (e.key === '[' || e.code === 'BracketLeft') {
        e.preventDefault();
        releasePeek();
        audio.rewind(1.5);
        return;
      }

      // Alt+U: Soft-gate unlock current segment text (Stage 2)
      if (e.code === 'KeyU') {
        e.preventDefault();
        if (state.stage === 2) {
          toggleUnlockCurrentSegment();
        }
        return;
      }

      // Stage 2: Escalate ephemeral peek while holding Alt (Alt+H, Alt+Space, or Alt+1..4)
      if (state.stage === 2) {
        if (e.code === 'KeyH' || e.code === 'Space') {
          e.preventDefault();
          state.altHeld = true;
          const nextLvl =
            state.spoiler.mode === 'peeking' ? Math.min(4, state.spoiler.level + 1) : 1;
          requestPeek(nextLvl);
          return;
        }
        if (['1', '2', '3', '4'].includes(e.key)) {
          e.preventDefault();
          state.altHeld = true;
          requestPeek(Number(e.key));
          return;
        }
      }

      // Stage 4: Recitation controls (Alt+C, Alt+R, Alt+M, Alt+0..3)
      if (state.stage === 4) {
        if (e.code === 'KeyC') {
          e.preventDefault();
          toggleChorusing();
          return;
        }
        if (e.code === 'KeyR') {
          e.preventDefault();
          toggleRecording();
          return;
        }
        if (e.code === 'KeyM') {
          e.preventDefault();
          playSelfRecording();
          return;
        }
        if (['0', '1', '2', '3'].includes(e.key)) {
          e.preventDefault();
          setCueLevel(Number(e.key));
          return;
        }
      }
    }

    // Stage 1 keyboard navigation (Enter starts blind, Up/Down selects clip)
    if (state.stage === 1 && !ctrlOrMeta && !e.altKey) {
      // A re-render during lookup removes the focused button. Don't let
      // another Enter, including key repeat, start the previously selected clip.
      if (e.key === 'Enter' && (state.ytImport.open || dom.stageViewport.querySelector('.import-panel'))) {
        if (e.repeat && e.target?.closest?.('.import-panel')) e.preventDefault();
        if (e.target === document.body) return;
      }
      const tag = e.target?.tagName;
      if (
        tag === 'INPUT' ||
        tag === 'SELECT' ||
        tag === 'TEXTAREA' ||
        Boolean(e.target?.closest?.('.import-panel'))
      ) {
        return;
      }
      if (e.key === 'Enter' && e.target?.closest?.('button')) return;
      if (e.key === 'Enter' && state.clip && matchesLibrary(state.clip)) {
        e.preventDefault();
        startBlindOnActiveClip();
        return;
      }
      if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && state.clips.length > 0) {
        e.preventDefault();
        const visible = state.clips.filter(matchesLibrary);
        if (!visible.length) return;
        const curIdx = visible.findIndex(c => c.id === state.activeClipId);
        const delta = e.key === 'ArrowDown' ? 1 : -1;
        const nextIdx = curIdx < 0
          ? (delta < 0 ? visible.length - 1 : 0)
          : (curIdx + delta + visible.length) % visible.length;
        selectClip(visible[nextIdx].id);
      }
    }
  });

  // Immediate zero-leakage teardown when Alt is released!
  window.addEventListener('keyup', (e) => {
    if (e.key === 'Enter') paletteEnter = false;
    if (dom.notesDialog.open || dom.settings.open) return;
    if (e.key === 'Alt') {
      if (state.stage === 2) e.preventDefault();
      releasePeek();
    }
  });
}

// ============================================================================
// Boot
// ============================================================================
init();
