// The webview only talks to the local host. It never receives stored credentials.
import { getLocale, t } from './i18n.js';
import { rangeBounds, transcriptionGap } from './resume.js';

const label = (zh, en) => getLocale() === 'zh' ? zh : en;
const title = () => label('AI 精解设置', 'AI coach settings');

export async function showCoachSettings(dialog, { el, apiJson, onSave }) {
  const close = () => dialog.close();
  const message = el('div', { role: 'status', className: 'muted-note' });
  const body = el('div', { className: 'notes-list storage-list' }, [message]);
  dialog.replaceChildren(el('div', { className: 'section-head' }, [
    el('h2', { id: 'storage-title', className: 'section-title', text: title() }),
    el('button', { className: 'btn', text: t('notes.close'), onClick: close }),
  ]), body);
  dialog.showModal();

  let settings;
  try {
    settings = await apiJson('/api/coach');
  } catch {
    message.textContent = label('请在本机打开精解设置。', 'Open coach settings on this device.');
    return;
  }
  if (!dialog.open || !body.isConnected) return;
  const field = (name, placeholder, type = 'text') => el('input', {
    type, className: 'field-input', autocomplete: 'off', spellcheck: 'false',
    dataset: { testid: 'coach-' + name }, value: settings[name] || '', placeholder,
  });
  const group = (text, node) => el('label', { className: 'storage-row' }, [text, node]);
  const endpoint = field('endpoint', 'https://…/v1', 'url');
  const model = field('model', label('网关提供的模型名称', 'Model name from your gateway'));
  const key = field('key', settings.has_key
    ? label('留空沿用本次密钥', 'Leave blank to reuse this key')
    : label('按网关要求填写', 'If required by your gateway'), 'password');
  dialog.addEventListener('close', () => { key.value = ''; }, { once: true });
  endpoint.oninput = () => {
    if (settings.has_key) key.placeholder = endpoint.value.trim() === settings.endpoint
      ? label('留空沿用本次密钥', 'Leave blank to reuse this key')
      : label('新地址请重新填写密钥', 'Enter a key for the new endpoint');
  };
  const language = el('select', { className: 'field-select', dataset: { testid: 'coach-language' } },
    ['zh', 'en'].map(value => el('option', {
      value, selected: value === settings.language, text: value === 'zh' ? '中文' : 'English',
    })));
  const enabled = el('input', {
    type: 'checkbox', checked: settings.enabled, dataset: { testid: 'coach-enabled' },
  });
  const save = el('button', {
    className: 'btn btn-primary', text: label('保存设置', 'Save settings'),
    dataset: { testid: 'coach-save' },
    onClick: async () => {
      const config = {
        endpoint: endpoint.value.trim(), model: model.value.trim(), api_key: key.value.trim(),
        language: language.value, enabled: enabled.checked,
      };
      // A blank key reuses the current session. Avoid remounting the lesson and losing replies.
      if (!config.api_key && config.endpoint === settings.endpoint && config.model === settings.model &&
          config.language === settings.language && config.enabled === settings.enabled) return close();
      save.disabled = true;
      try {
        await apiJson('/api/coach', { method: 'PUT', body: JSON.stringify(config) });
        if (body.isConnected) close();
        onSave();
      } catch {
        message.textContent = label('请检查地址、模型和密钥后重试。', 'Check the endpoint, model and key, then try again.');
        save.disabled = false;
      }
    },
  });
  body.replaceChildren(
    group(label('讲解语言', 'Teaching language'), language),
    group(label('兼容 OpenAI 的网关地址（HTTPS 或本机 HTTP）', 'OpenAI-compatible endpoint (HTTPS or loopback HTTP)'), endpoint),
    group(label('模型', 'Model'), model),
    group(label('API 密钥', 'API key'), key),
    el('label', {}, [enabled, label(' 本次启用 AI 精解', ' Enable AI coaching for this session')]),
    el('div', { className: 'muted-note', text: label(
      '进入精解后，Mora 会把当前句段和后两个句段连同相邻文本发给网关。练习时点「显示译文」，若没有缓存，会请求本句精解。追问会附上选文、讲解和近期对话。网关可能收费。停用精解或退出应用后清除密钥，已生成的讲解可离线阅读。',
      'Deep Understanding sends the current segment and the next two with nearby text to your gateway. Show translation requests a lesson for the current sentence if no translation is cached. Questions include the selection, lesson and recent conversation. Gateway fees may apply. Disabling coaching or quitting clears the key. Saved lessons work offline.',
    ) }),
    message, save,
  );
}

// One active request leaves room for playback, typing and follow-ups. Promote
// the new current segment ahead of any outstanding lookahead or full clip.
export function createCoach({ state, el, apiJson, currentLesson, openSettings, update }) {
  let pending = [];
  let busy = false;
  let batch = false;
  let failed = false;
  let failedDuringLoad;
  let clipId;
  let revision = 0;

  function reset() {
    revision++;
    pending = [];
    batch = failed = false;
    failedDuringLoad = undefined;
    clipId = state.activeClipId;
  }

  // Keep higher-priority requests, stopping just before the failed one.
  function stopBefore(queue, id) {
    const index = queue.indexOf(id);
    if (index < 0) return false;
    queue.length = index;
    return true;
  }

  function prepare(whole = false, transcriptUpdate = false) {
    const data = currentLesson();
    if (!data?.coach_enabled || state.stage !== 3) return;
    if (clipId !== state.activeClipId) reset();
    const { segments } = state.clip;
    const { last } = rangeBounds(segments, state.practiceRange);
    const index = state.segmentIdx;
    const upcoming = segments.slice(index + Number(data.ai_ready), Math.min(last + 1, index + 3));
    const priority = [];
    for (const segment of upcoming) {
      if (segment !== segments[index] && transcriptionGap(state.clip,
        segments[index].original_end_ms, segment.original_start_ms) !== null) break;
      priority.push(segment.id);
    }
    const interrupted = !whole && stopBefore(priority, failedDuringLoad);
    failedDuringLoad = undefined;
    // Background transcription must not silently retry a failed paid call.
    if (transcriptUpdate && (failed || batch)) return render();
    if (whole) batch = true;
    // Navigation replaces automatic lookahead. Only a requested full lesson
    // may continue to process segments outside the new window.
    pending = batch
      ? [...new Set([...priority, ...(whole ? segments.map(s => s.id) : pending)])]
      : priority;
    if (!interrupted) failed = false;
    render();
    void pump();
  }

  async function pump() {
    if (busy) return;
    busy = true;
    while (pending.length && state.activeClipId === clipId && (batch || (state.stage === 3 && currentLesson()?.coach_enabled))) {
      const lessonKey = currentLesson()?.lesson_key;
      const id = pending.shift();
      const started = revision;
      try {
        const path = '/api/clips/' + encodeURIComponent(clipId) + '/segments/' + id + '/coach';
        const lesson = await apiJson(path, { method: 'POST', body: '{}' });
        if (started !== revision || state.activeClipId !== clipId) continue;
        const data = currentLesson();
        if (data?.lesson_key === lesson.lesson_key && !data.ai_ready) {
          // A split sentence can have different segment IDs. Keep the local
          // report and any conversation for the segment that's still open.
          // A new report may insert explanations before checked offline
          // items. Keep the original object for content-based reconciliation.
          state.coach.data = {
            ...data, translation: lesson.translation, explanations: lesson.explanations,
            examples: lesson.examples, ai_ready: true,
          };
          if (state.stage === 3) update(state.coach.data);
        }
      } catch {
        if (started !== revision) continue;
        // Navigation can promote this prefetch before or after its cache lookup finishes.
        if (state.coach?.loading) failedDuringLoad = id;
        if (!batch && stopBefore(pending, id)) {
          failed = true;
        } else if (batch || failedDuringLoad != null || lessonKey === currentLesson()?.lesson_key) {
          pending = [];
          // Retry the scope the learner requested, even beyond lookahead.
          failed = batch ? 'whole' : 'lookahead';
        }
      }
    }
    busy = batch = false;
    render();
  }

  function render() {
    const grid = document.getElementById('deep-coach-grid');
    if (!grid) return;
    const panel = document.getElementById('ai-coach') || el('div', { id: 'ai-coach' });
    if (!panel.isConnected) grid.before(panel);
    const data = currentLesson();
    if (!data) {
      panel.replaceChildren();
      return;
    }
    const button = (id, text, onClick) => el('button', {
      type: 'button', className: 'btn', dataset: { testid: 'coach-' + id }, text, onClick,
    });
    const actions = el('div', { className: 'section-head-actions' }, [
      button('settings', title(), openSettings),
    ]);
    let status = data.ai_ready ? label('已保存精解', 'Saved lesson') : '';
    if (data.coach_enabled) {
      if (failed) {
        status = label('生成中断，已保留离线内容', 'Generation stopped. Offline lessons are available.');
        actions.prepend(button('retry', label('重试', 'Retry'), () => prepare(failed === 'whole')));
      } else if (batch) {
        status = label('正在准备整片精解', 'Preparing the full clip');
      } else if (!data.ai_ready) {
        status = label('正在生成精解…', 'Preparing your lesson…');
      }
      if (!batch && state.clip.transcript_complete !== false) {
        actions.prepend(button('whole', label('生成整片精解', 'Explain full clip'), () => prepare(true)));
      }
    }
    const header = el('div', { className: 'section-head' }, [
      el('span', { role: 'status', className: 'muted-note', text: status }), actions,
    ]);
    // Prefetch completion only changes the status. Keep any selected text.
    const version = [data.lesson_key, data.ai_ready, getLocale()].join(':');
    if (panel.firstChild && panel.version === version) {
      panel.firstChild.replaceWith(header);
      return;
    }
    panel.version = version;
    panel.replaceChildren(header);
    if (!data.ai_ready) return;
    const titles = [
      label('短语与语境义', 'Phrases and meaning'), label('文化背景', 'Cultural context'),
      label('句法拆解', 'Sentence structure'), label('换个说法', 'Variations'),
      label('弱读、连读与重音', 'Weak forms, linking and stress'),
    ];
    const key = 'mora.coach.' + data.lesson_key;
    let initial = '0';
    try { initial = localStorage.getItem(key) ?? '0'; } catch { /* Storage disabled */ }
    const expanded = new Set(initial.split(','));
    data.explanations.forEach((text, i) => {
      if (!text) return;
      const section = el('details', { className: 'coach-section', dataset: { testid: 'coach-section-' + i } }, [
        el('summary', { text: titles[i] }),
        el('p', { dataset: { studyText: true }, text }),
      ]);
      if (i === 3) {
        for (const example of data.examples) {
          section.append(el('p', { lang: 'en', dataset: { studyExample: true }, text: example }));
        }
      }
      section.open = expanded.has(String(i));
      section.ontoggle = () => {
        if (!section.isConnected) return;
        if (section.open) expanded.add(String(i));
        else expanded.delete(String(i));
        try { localStorage.setItem(key, [...expanded].join(',')); } catch { /* Storage disabled */ }
      };
      panel.append(section);
    });
  }

  return { prepare, render, reset };
}
