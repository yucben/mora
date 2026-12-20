// A range can cross several inline pronunciation highlights. DOM offsets and
// String.slice both count UTF-16 code units. Keep the exact occurrence selected.
export function lessonSelection() {
  const selection = window.getSelection();
  if (!selection?.rangeCount || selection.isCollapsed) return '';
  const range = selection.getRangeAt(0);
  for (const node of document.querySelectorAll('[data-testid="deep-segment-text"], [data-study-example], [data-study-text]')) {
    if (!range.intersectsNode(node)) continue;
    if (!node.contains(range.commonAncestorContainer)) return null;
    const prefix = range.cloneRange();
    prefix.selectNodeContents(node);
    prefix.setEnd(range.startContainer, range.startOffset);
    const raw = range.toString();
    const text = raw.trim();
    if (!text) return null;
    const start = prefix.toString().length + raw.indexOf(text);
    return {
      text, sentence: node.textContent, start, end: start + text.length,
      example: !node.matches('[data-testid="deep-segment-text"]'),
    };
  }
  return '';
}

// Missing timings can occur anywhere, even between two timed words.
// A timestamp is unambiguous only if its earliest and latest matches agree.
function letters(text) {
  return text.replace(/[^\p{L}\p{N}]/gu, '').toLowerCase();
}

export function selectionWindow(context, words, selection) {
  if (!context || !words?.length || !selection || selection.example ||
      selection.sentence !== context.sentence) return null;
  const { sentence, start, end } = selection;
  if (!letters(sentence.slice(start, end))) return null;
  const tokens = [...sentence.matchAll(/\S+/gu)]
    .map(m => ({ text: letters(m[0]), start: m.index, end: m.index + m[0].length }))
    .filter(token => token.text);
  const timed = words.filter(w => w.start_ms >= context.start_ms && w.end_ms <= context.end_ms && letters(w.text));
  if (!timed.length || timed.length > tokens.length) return null;
  let prev = context.start_ms;
  for (const word of timed) {
    if (word.start_ms < prev || word.end_ms <= word.start_ms) return null;
    prev = word.end_ms;
  }
  const earliest = [];
  let pos = 0;
  for (const word of timed) {
    const text = letters(word.text);
    while (pos < tokens.length && tokens[pos].text !== text) pos++;
    if (pos === tokens.length) return null;
    earliest.push(pos++);
  }
  pos = tokens.length - 1;
  for (let i = timed.length - 1; i >= 0; i--) {
    const text = letters(timed[i].text);
    while (tokens[pos].text !== text) pos--;
    if (earliest[i] === pos) tokens[pos].timing = timed[i];
    pos--;
  }
  const selected = token => token.end > start && token.start < end &&
    letters(sentence.slice(Math.max(start, token.start), Math.min(end, token.end)));
  const span = tokens.filter(selected);
  if (!span.length || span.some(token => !token.timing)) return null;
  return { start_ms: span[0].timing.start_ms, end_ms: span.at(-1).timing.end_ms };
}
