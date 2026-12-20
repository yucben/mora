import { t } from './i18n.js';

function size(bytes) {
  if (bytes < 1024) return bytes + ' B';
  if (bytes < 1048576) return (bytes / 1024).toFixed(1) + ' KiB';
  return (bytes / 1048576).toFixed(2) + ' MiB';
}

export function showStorage(dialog, { el, apiJson, openTrash, openCoachSettings }) {
  const button = (key, onClick) => el('button', { type: 'button', className: 'btn', text: t(key), onClick });
  const list = el('div', { className: 'notes-list storage-list' });
  const message = el('p', { role: 'status', className: 'muted-note' });
  const close = button('notes.close', () => dialog.close());
  dialog.replaceChildren(el('div', { className: 'section-head' }, [
    el('h2', { id: 'storage-title', className: 'section-title', text: t('storage.title') }),
    el('div', { className: 'section-head-actions' }, [button('storage.coach', openCoachSettings), close]),
  ]), list);
  dialog.showModal();
  refresh();

  async function refresh(target) {
    list.replaceChildren(message);
    message.textContent = t('storage.working');
    let result = '';
    if (target) {
      try {
        const response = await apiJson('/api/storage', { method: 'DELETE', body: JSON.stringify(target) });
        if (response.cleaned !== true) throw new Error();
        result = t('storage.done');
      } catch (err) {
        result = t(err.message.startsWith('HTTP 429') ? 'storage.busy' : 'storage.failed');
      }
    }
    try {
      const usage = await apiJson('/api/storage');
      message.textContent = result;
      const rows = [
        row('learning', usage.learning),
        row('model', usage.model, 'remove'),
        ...(usage.tools == null ? [] : [row('tools', usage.tools, 'removeTools')]),
        row('cache', usage.cache, 'clear'),
        row('trash', usage.trash, 'review'),
      ];
      list.replaceChildren(...rows, message);
    } catch {
      message.textContent = t('storage.unavailable');
    }
    if (target && list.isConnected && dialog.open) close.focus();
  }

  function row(key, bytes, action) {
    const title = el('div', { className: 'section-head' }, [
      el('strong', { text: t('storage.' + key) }),
      el('span', { text: bytes === null ? t('storage.external') : size(bytes) }),
    ]);
    const body = el('div', { className: 'storage-row', dataset: { testid: 'storage-' + key } }, [title]);
    if (!action || bytes === null) return body;
    const controls = el('div', { className: 'section-head-actions' });
    const manage = button('storage.' + action, () => {
      if (key === 'trash') {
        dialog.close();
        openTrash();
      } else if (key === 'cache') {
        refresh(key);
      } else {
        const cancel = button('notes.cancel', () => {
          prompt.remove();
          manage.disabled = false;
          manage.focus();
        });
        const confirm = button('storage.' + action, () => refresh(key));
        confirm.classList.add('btn-danger-active');
        const prompt = el('div', { className: 'storage-confirm' }, [
          el('p', { text: t(key === 'tools' ? 'storage.confirmTools' : 'storage.confirm') }),
          el('div', { className: 'section-head' }, [confirm, cancel]),
        ]);
        manage.disabled = true;
        body.append(prompt);
        cancel.focus();
      }
    });
    manage.disabled = !bytes && key !== 'trash';
    controls.append(manage);
    body.append(controls);
    return body;
  }
}
