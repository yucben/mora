import { lookupWord, pronounce, stopWord } from './dictionary.js';
import { t } from './i18n.js';

export { stopWord };

const message = key => t('dictionary.' + key);

// Resolve a click against rendered character bounds. Keep the original text nodes
// intact so a drag selection can cross a weak-form highlight or span many words.
function clickedWord(event, block) {
  const { clientX: x, clientY: y } = event;
  const caret = document.caretPositionFromPoint?.(x, y);
  const legacy = caret ? null : document.caretRangeFromPoint?.(x, y);
  const node = caret?.offsetNode ?? legacy?.startContainer;
  const offset = caret?.offset ?? legacy?.startOffset;
  const range = document.createRange();
  if (node?.nodeType !== Node.TEXT_NODE || !block.contains(node)) return null;
  for (const pos of [offset, offset - 1]) {
    if (pos < 0 || pos >= node.length || !/[a-z'’]/i.test(node.data[pos])) continue;
    range.setStart(node, pos);
    range.setEnd(node, pos + 1);
    const bounds = range.getBoundingClientRect();
    if (x < bounds.left || x > bounds.right || y < bounds.top || y > bounds.bottom) continue;
    range.selectNodeContents(block);
    range.setEnd(node, pos);
    return { start: range.toString().length, bounds };
  }
  return null;
}

function place(card, bounds) {
  const { width, height } = card.getBoundingClientRect();
  const x = Math.min(bounds.left - 24, innerWidth - width - 12);
  const y = bounds.bottom + height + 20 < innerHeight ? bounds.bottom + 8 : bounds.top - height - 8;
  card.style.left = Math.max(12, x) + 'px';
  card.style.top = Math.max(12, y) + 'px';
}

export function attachDictionary(root, { el, audio, onQuestion }) {
  // Let WebView2 enumerate local voices before the first playback request.
  window.speechSynthesis?.getVoices();
  const card = el('aside', {
    className: 'word-card', popover: 'auto', dataset: { testid: 'word-card' },
    'aria-label': message('senses'),
  });
  root.append(card);
  let version = 0;
  card.addEventListener('beforetoggle', event => {
    if (event.newState === 'closed') {
      stopWord();
      version++;
      card.replaceChildren();
    }
  });

  root.addEventListener('click', async event => {
    const current = ++version;
    const block = event.target.closest('[data-testid="deep-segment-text"], [data-study-example]');
    if (!block || !window.getSelection().isCollapsed) return;
    const hit = clickedWord(event, block);
    if (!hit) return;
    const example = block.hasAttribute('data-study-example');
    const sentence = block.textContent;
    let result;
    try {
      result = await lookupWord({
        sentence, start: hit.start,
        previous: !example && root.querySelector('[data-testid="deep-context-prev"][lang="en"]')?.textContent,
        next: !example && root.querySelector('[data-testid="deep-context-next"][lang="en"]')?.textContent,
      });
      if (!result) return;
    } catch {
      result = { word: '', senses: [], surfaceSenses: [] };
    }
    if (current !== version || !block.isConnected || !window.getSelection().isCollapsed) return;

    const { word, lemma, ipa, lemmaIpa, senses, surfaceSenses, phrase, start } = result;
    const status = el('div', { role: 'status', className: 'muted-note' });
    const button = (name, onClick) => el('button', {
      type: 'button', className: 'btn', text: message(name), onClick,
      dataset: { testid: 'word-' + name },
    });
    const listen = text => {
      audio.stopAll();
      pronounce(text, source => { status.textContent = message(source); });
    };
    const line = (label, text) => el('div', {}, [
      el('span', { className: 'muted-note', text: message(label) + '　' }), text,
    ]);
    const sources = el('details', {}, [el('summary', { text: message('sources') })]);
    sources.addEventListener('toggle', async () => {
      if (!sources.open || sources.childElementCount > 1) return;
      const license = el('div', { className: 'word-licenses' });
      sources.append(license);
      try {
        const response = await fetch('/assets/dictionary.txt');
        if (!response.ok) throw new Error('Missing licenses');
        license.textContent = await response.text();
      } catch {
        license.textContent = message('error');
      }
    });
    const inflected = lemma && lemma !== word.toLowerCase().replaceAll('’', "'");
    const more = el('div', { hidden: true, className: 'word-more' }, [
      ...senses.slice(1).map(text => el('div', { text })),
      ...(surfaceSenses.length ? [el('strong', { text: word }), ...surfaceSenses.map(text => el('div', { text }))] : []),
      onQuestion && word ? button('question', () => {
        card.hidePopover();
        onQuestion({ text: word, sentence, start, end: start + word.length, example });
      }) : null,
      sources,
    ]);
    const expand = button('details', () => {
      more.hidden = false;
      expand.hidden = true;
      card.classList.add('is-expanded');
      card.style.removeProperty('left');
      card.style.removeProperty('top');
      close.focus();
    });
    const close = el('button', {
      type: 'button', className: 'icon-mini', text: '×',
      'aria-label': message('close'), onClick: () => card.hidePopover(),
    });
    card.classList.remove('is-expanded');
    card.replaceChildren(
      el('div', { className: 'section-head' }, [
        el('strong', { lang: 'en', text: phrase?.text || word || message('error') }), close,
      ]),
    );
    if (phrase) card.append(line(phrase.contextual ? 'context' : 'phrase', phrase.meaning));
    if (word) {
      card.append(el('div', { className: 'word-phonetics', lang: 'en' }, [
        phrase ? el('strong', { text: word }) : null,
        ipa ? 'US /' + ipa + '/' : null,
        inflected ? line('lemma', lemma + ' /' + lemmaIpa + '/') : null,
      ]));
      card.append(senses.length ? line('senses', senses[0]) : message('missing'));
      card.append(el('div', { className: 'section-head-actions' }, [
        button('play', () => listen(word)),
        !example ? button('replay', () => {
          status.textContent = '';
          audio.replay();
        }) : null,
        expand,
      ]), status, more);
    }
    card.showPopover();
    place(card, hit.bounds);
    card.querySelector('button').focus({ preventScroll: true });
  });
}
