import { lookupWord } from './dictionary.js';
import { t } from './i18n.js';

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
    if (pos < 0 || pos >= node.length || !/[a-z'’‑-]/i.test(node.data[pos])) continue;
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
  const card = el('aside', {
    className: 'word-card', popover: 'auto', dataset: { testid: 'word-card' },
    'aria-label': message('senses'),
  });
  root.append(card);
  let version = 0;
  card.addEventListener('beforetoggle', event => {
    if (event.newState === 'closed') {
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

    const { word, lemma, ipa, lemmaIpa, senses, inflected, surfaceSenses, phrase, start } = result;
    const button = (name, onClick) => el('button', {
      type: 'button', className: 'btn', text: message(name), onClick,
      dataset: { testid: 'word-' + name },
    });
    const line = (label, text) => el('div', {}, [
      el('span', { className: 'muted-note', text: message(label) + '　' }), text,
    ]);
    const readings = (prefix, value) => {
      if (!value) return [];
      if (!Array.isArray(value)) return [prefix + ' /' + value + '/'];
      return value.map(([sound, usage]) => el('span', {}, [
        prefix + ' /' + sound + '/ ', el('span', { lang: 'zh-CN', text: usage }),
      ]));
    };
    const more = el('div', { hidden: true, className: 'word-more' }, [
      ...senses.slice(1).map(text => el('div', { text })),
      ...(surfaceSenses.length ? [el('strong', { text: word }), ...surfaceSenses.map(text => el('div', { text }))] : []),
    ]);
    const expand = more.childElementCount ? button('details', () => {
      more.hidden = false;
      expand.hidden = true;
      place(card, hit.bounds);
      close.focus({ preventScroll: true });
    }) : null;
    const question = onQuestion && word ? button('question', () => {
      card.hidePopover();
      onQuestion({ text: word, sentence, start, end: start + word.length, example });
    }) : null;
    const close = el('button', {
      type: 'button', className: 'icon-mini', text: '×',
      'aria-label': message('close'), onClick: () => card.hidePopover(),
    });
    card.replaceChildren(
      el('div', { className: 'section-head' }, [
        el('strong', { lang: 'en', text: phrase?.text || word || message('error') }), close,
      ]),
    );
    if (phrase) card.append(line(phrase.contextual ? 'context' : 'phrase', phrase.meaning));
    if (word) {
      card.append(el('div', { className: 'word-phonetics', lang: 'en' }, [
        phrase ? el('strong', { text: word }) : null,
        ...readings('US', ipa),
        ...(inflected ? readings(lemma, lemmaIpa).map(entry => line('lemma', entry)) : []),
      ]));
      card.append(senses.length ? line('senses', senses[0]) : message('missing'), more);
      card.append(el('div', { className: 'section-head-actions' }, [
        el('a', {
          className: 'btn', text: message('cambridge'), dataset: { testid: 'word-cambridge' },
          onClick: () => audio.stopNative(false),
          onAuxClick: event => { if (event.button === 1) audio.stopNative(false); },
          href: result.cambridgeUrl, target: '_blank', rel: 'noopener noreferrer',
        }),
        !example ? button('replay', () => audio.replay()) : null,
        expand, question,
      ]));
    }
    card.showPopover();
    place(card, hit.bounds);
    card.querySelector('button').focus({ preventScroll: true });
  });
}
