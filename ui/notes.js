import { t } from './i18n.js';
import { questionLabel } from './questions.js';

// Keep review independent of the current clip. All note text, drafts and audio
// belong to this opening of the dialog and leave the DOM when it closes.
export async function showStudyNotes(dialog, { api, el, formatMs }) {
  const dirty = new Set();
  const list = el('div', { className: 'notes-list', text: t('notes.loading') });
  const close = button('close', 'close-notes-btn', requestClose);
  const discard = el('div', { className: 'section-head', hidden: true }, [
    t('notes.discard'),
    el('div', { className: 'section-head-actions' }, [
      button('cancel', 'cancel-discard-btn', cancelDiscard),
      button('discardNow', 'discard-notes-btn', finish, 'btn-danger-active'),
    ]),
  ]);
  let currentPlayer = null;

  function button(label, testid, onClick, style = '') {
    return el('button', {
      type: 'button', className: `btn ${style}`, dataset: { testid }, text: t('notes.' + label), onClick,
    });
  }

  function releasePlayer() {
    if (!currentPlayer) return;
    currentPlayer.pause();
    if (currentPlayer.src) {
      URL.revokeObjectURL(currentPlayer.src);
      currentPlayer.removeAttribute('src');
      currentPlayer.load();
    }
    currentPlayer = null;
  }

  function finish() {
    releasePlayer();
    dialog.close();
    dialog.replaceChildren();
    dialog.oncancel = null;
  }

  function cancelDiscard() {
    discard.hidden = true;
    list.inert = false;
    close.focus();
  }

  function requestClose() {
    if (list.querySelector('[aria-busy]')) return;
    if (!dirty.size) return finish();
    discard.hidden = false;
    list.inert = true;
    discard.querySelector('button').focus();
  }

  function showEmpty() {
    list.replaceChildren(el('div', {
      className: 'muted-note', dataset: { testid: 'notes-empty' }, text: t('notes.empty'),
    }));
  }

  function renderNote(note) {
    const card = el('article', {
      className: 'note-item', dataset: { testid: 'note-item', noteId: note.id },
    });
    const feedback = el('span', {
      role: 'status', className: 'muted-note', dataset: { testid: 'note-feedback' },
    });
    const player = el('audio', { dataset: { testid: 'note-audio' } });
    const play = button('play', 'note-play-btn', togglePlay);
    const comment = el('textarea', {
      rows: 2, className: 'field-input', dataset: { testid: 'note-comment' },
      value: note.comment, placeholder: t('notes.comment'), 'aria-label': t('notes.comment'),
    });
    // The textarea normalizes CRLF to LF, including comments saved by other clients.
    let savedComment = comment.value;
    const status = el('select', {
      className: 'field-select', dataset: { testid: 'note-status' }, 'aria-label': t('notes.status'),
    }, ['pending', 'reviewing', 'mastered'].map((value) =>
      el('option', { value, text: t('notes.' + value), selected: value === note.status })
    ));
    const update = button('update', 'note-update-btn', () => persist(false), 'btn-primary');
    const remove = button('delete', 'note-delete-btn', () => confirmDelete(true), 'btn-ghost');
    const cancel = button('cancel', 'note-cancel-delete-btn', () => confirmDelete(false));
    const confirm = button('deleteNow', 'note-confirm-delete-btn', () => persist(true), 'btn-danger-active');
    const prompt = el('div', { className: 'section-head', hidden: true }, [
      t(note.example ? 'notes.confirmExample' : 'notes.confirm'), el('div', { className: 'section-head-actions' }, [cancel, confirm]),
    ]);
    const actions = el('div', { className: 'section-head-actions' }, [remove, update]);

    function confirmDelete(show) {
      actions.hidden = show;
      prompt.hidden = !show;
      (show ? cancel : remove).focus();
    }

    function trackChanges() {
      feedback.textContent = '';
      update.disabled = comment.value === savedComment && status.value === note.status;
      if (update.disabled) dirty.delete(card);
      else dirty.add(card);
    }
    comment.oninput = status.onchange = trackChanges;
    trackChanges();

    async function persist(deleting) {
      card.setAttribute('aria-busy', 'true');
      for (const control of [comment, status, update, remove, cancel, confirm]) control.disabled = true;
      try {
        if (deleting) {
          await api.deleteNote(note.id);
          if (currentPlayer === player) releasePlayer();
          dirty.delete(card);
          const neighbor = card.nextElementSibling || card.previousElementSibling;
          card.remove();
          if (!list.childElementCount) showEmpty();
          (neighbor?.querySelector('button') || close).focus();
          return;
        }
        const changes = {};
        if (comment.value !== savedComment) changes.comment = comment.value;
        if (status.value !== note.status) changes.status = status.value;
        note = await api.updateNote(note.id, changes);
        comment.value = note.comment;
        savedComment = comment.value;
        status.value = note.status;
        trackChanges();
        feedback.textContent = t('notes.updated');
      } catch (err) {
        feedback.textContent = t(deleting ? 'status.deleteFailed' : 'status.saveFailed', { error: err.message });
      } finally {
        card.removeAttribute('aria-busy');
        for (const control of [comment, status, remove, cancel, confirm]) control.disabled = false;
        update.disabled = !dirty.has(card);
      }
    }

    // The local host serves a complete WAV, without HTTP range requests.
    async function togglePlay() {
      if (!player.paused) {
        player.pause();
        return;
      }
      if (currentPlayer !== player) releasePlayer();
      currentPlayer = player;
      play.disabled = true;
      try {
        if (!player.src) {
          const bytes = await api.noteAudio(note.id);
          if (!card.isConnected || currentPlayer !== player) return;
          player.src = URL.createObjectURL(new Blob([bytes], { type: 'audio/wav' }));
        }
        await player.play();
      } catch (err) {
        if (err.name !== 'AbortError') feedback.textContent = t('notes.audioFailed');
      } finally {
        play.disabled = false;
      }
    }
    player.onplay = () => { play.textContent = t('notes.pause'); };
    player.onpause = () => { play.textContent = t('notes.play'); };
    player.onended = () => { play.textContent = t('notes.play'); };

    const heading = el('h3', { lang: 'en', dataset: { testid: 'note-selected-text' } });
    const sentence = el('span', { lang: 'en', dataset: { testid: 'note-sentence' }, text: note.sentence });
    const wholeSentence = note.selected_text === note.sentence;
    if (wholeSentence) heading.append(sentence);
    else heading.textContent = note.selected_text;
    card.append(el('div', {
      className: 'muted-note', dataset: { testid: 'note-source' },
      text: note.example ? `${note.title} · ${t('notes.example')}` :
        `${note.title} · ${note.source} · ${formatMs(note.start_ms)} – ${formatMs(note.end_ms)}`,
    }), heading);
    if (!wholeSentence) card.append(sentence);
    if (note.translation) {
      card.append(el('div', {
        className: 'note-translation', dataset: { testid: 'note-translation' }, text: note.translation,
      }));
    }
    for (const text of note.explanations || []) {
      card.append(el('div', { dataset: { testid: 'note-explanation' }, text }));
    }
    for (const { question, answer, selection } of note.answers || []) {
      card.append(el('div', { dataset: { testid: 'note-answer' } }, [
        el('strong', { text: questionLabel(question, selection) }), ' ', answer,
      ]));
    }
    card.append(
      el('div', { className: 'section-head' }, note.example ? [status] : [play, player, status]),
      comment,
      el('div', { className: 'section-head' }, [feedback, actions]),
      prompt
    );
    return card;
  }

  dialog.replaceChildren(
    el('div', { className: 'section-head' }, [
      el('h2', { id: 'notes-title', className: 'section-title', text: t('notes.title') }), close,
    ]),
    discard, list
  );
  dialog.oncancel = (event) => {
    event.preventDefault();
    if (!discard.hidden) cancelDiscard();
    else requestClose();
  };
  dialog.showModal();
  try {
    const { notes } = await api.listNotes();
    if (!list.isConnected) return;
    if (!notes.length) showEmpty();
    else list.replaceChildren(...notes.map(renderNote));
  } catch {
    list.replaceChildren(el('div', { role: 'alert', text: t('notes.loadFailed') }));
  }
}
