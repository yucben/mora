import { t } from './i18n.js';

export function questionLabel(question, selection) {
  return selection?.text ? '“' + selection.text + '” · ' + question : question;
}

// The panel belongs to one mounted segment. Keep the conversation out of
// session storage and the reusable coach report, even after a note is saved.
export function questionPanel({ el, ask, selection, pin, includeOption }) {
  const panel = el('div', { className: 'lesson-questions', hidden: true });
  const target = el('button', {
    type: 'button', className: 'btn question-target', dataset: { testid: 'question-selection' },
    onClick: () => pin(null),
  });
  const topics = ['translate', 'grammar', 'sound'];
  const presets = topics.map(name => el('button', {
    type: 'button', className: 'pill', dataset: { testid: 'ask-' + name },
    onClick: () => submit(t('questions.' + name + 'Prompt')),
  }));
  const input = el('input', {
    type: 'text', className: 'field-input', dataset: { testid: 'question-input' },
    autocomplete: 'off', spellcheck: 'false',
    onKeydown: e => {
      if (e.key === 'Enter' && !e.isComposing && e.keyCode !== 229) {
        e.preventDefault();
        if (!e.repeat) submit(input.value.trim(), true);
      }
    },
  });
  const send = el('button', {
    type: 'button', className: 'btn', dataset: { testid: 'ask-submit' },
    onClick: () => submit(input.value.trim(), true),
  });
  const status = el('div', { role: 'status', className: 'muted-note' });
  const replies = el('div', { className: 'question-replies', 'aria-live': 'polite' });
  panel.append(
    el('div', { className: 'section-head-actions' }, [target, ...presets]),
    replies, status, el('div', { className: 'question-form' }, [input, send]),
  );
  panel.addEventListener('pointerdown', event => {
    if (!event.target.closest('button, input')) return;
    const span = selection();
    if (span) pin(span);
  });

  let lessonKey;
  let segmentId;
  let pending;
  let message;
  function feedback(key) {
    message = key;
    status.textContent = key ? t('questions.' + key) : '';
  }
  let turns = [];

  panel.setTarget = span => {
    target.hidden = !span;
    if (span) target.textContent = t('notes.clearSelection', { text: span.text });
    for (const button of [...presets, send]) button.disabled = pending || span === null;
  };
  panel.focusQuestion = ({ text, sentence, start, end, example }) => {
    pin({ text, sentence, start, end, example });
    input.focus();
  };

  panel.sync = (data, extras) => {
    panel.hidden = !data?.coach_enabled || !data.lesson_key;
    if (lessonKey !== data?.lesson_key || panel.hidden) {
      turns = [];
      replies.replaceChildren();
      input.value = '';
      feedback(null);
      pending = null;
    }
    lessonKey = data?.lesson_key;
    segmentId = data?.segment_id;
    if (panel.hidden) return;
    presets.forEach((button, i) => { button.textContent = t('questions.' + topics[i]); });
    feedback(message);
    input.placeholder = t('questions.prompt');
    input.setAttribute('aria-label', input.placeholder);
    send.textContent = t('questions.send');
    for (const turn of turns) extras?.append(turn.option);
    panel.setTarget(selection());
  };

  return panel;

  async function submit(question, typed = false) {
    if (!question || pending || panel.hidden) return;
    const span = selection();
    if (span === null) return;
    // A later selection or a whole-sentence save must not retarget this reply.
    const answerSelection = span ? {
      text: span.text, segment_id: span.source?.id ?? segmentId, example: span.example,
    } : undefined;
    const request = {};
    const scope = JSON.stringify(span);
    const history = turns.filter(turn => turn.scope === scope).slice(-8).map(turn => turn.pair);
    pending = request;
    feedback('waiting');
    panel.setTarget(span);
    try {
      const { answer } = await ask({ lesson_key: lessonKey, question, selection: span || undefined, history });
      if (!panel.isConnected || pending !== request) return;
      if (!answer?.trim()) throw new Error('Empty answer');
      if (typed && input.value.trim() === question) input.value = '';
      const label = questionLabel(question, answerSelection);
      const option = includeOption('answer', turns.length, label);
      const pair = { question, answer };
      option.querySelector('input').reply = { ...pair, selection: answerSelection };
      turns.push({ scope, pair, option });
      document.querySelector('#note-options .note-extras')?.append(option);
      replies.append(el('div', {}, [
        el('strong', { text: label }),
        el('div', { dataset: { testid: 'question-answer', studyText: true }, text: answer }),
      ]));
      feedback('saveHelp');
    } catch (err) {
      if (pending === request) {
        feedback(err.message.startsWith('HTTP 409') ? 'changed' : 'failed');
      }
    } finally {
      if (pending === request) {
        pending = null;
        panel.setTarget(selection());
      }
    }
  }
}
