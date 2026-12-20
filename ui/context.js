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

// Align against the whole available run of timed words, so a repeated word
// resolves to the selected occurrence. A partial run must have a unique match.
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
  const run = timed.map(w => letters(w.text));
  let offset = -1;
  for (let i = 0; i <= tokens.length - timed.length; i++) {
    if (!run.every((text, j) => tokens[i + j].text === text)) continue;
    if (offset !== -1) return null;
    offset = i;
  }
  if (offset === -1) return null;
  const selected = token => token.end > start && token.start < end &&
    letters(sentence.slice(Math.max(start, token.start), Math.min(end, token.end)));
  const first = timed[tokens.findIndex(selected) - offset];
  const last = timed[tokens.findLastIndex(selected) - offset];
  return first && last ? { start_ms: first.start_ms, end_ms: last.end_ms } : null;
}
