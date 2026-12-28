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
    if (node.matches('.weak-form-phrase')) {
      const sentence = document.querySelector('[data-testid="deep-segment-text"]')?.textContent;
      return weakFormSelection(sentence, node.textContent, start, start + text.length);
    }
    const source = node.studySource;
    if (node.matches('.context-neighbor') && !source) return null;
    return {
      text, sentence: node.textContent, start, end: start + text.length,
      example: !source && !node.matches('[data-testid="deep-segment-text"]'),
      source,
    };
  }
  return '';
}

// The weak-form list collapses repetitions and may lowercase the headword.
// Only map a unique, whole word back to its exact spelling and UTF-16 offsets.
// A learner must choose repeated words in the transcript, not an arbitrary hit.
export function weakFormSelection(sentence, phrase, start, end) {
  if (!sentence) return null;
  const normalize = word => word.replaceAll('’', "'").toLowerCase();
  const key = normalize(phrase);
  const words = sentence.matchAll(/[\p{L}\p{N}]+(?:['’‑-][\p{L}\p{N}]+)*/gu);
  let offset = null;
  for (const word of words) {
    if (normalize(word[0]) !== key) continue;
    if (offset !== null) return null;
    offset = word.index;
  }
  if (offset === null) return null;
  start += offset;
  end += offset;
  return { text: sentence.slice(start, end), sentence, start, end, example: false };
}

// The visible neighbors flank the whole sentence, which can span several
// segments. Segment IDs need not follow transcript order, and text may repeat.
export function neighborSource(segments, context, side) {
  if (!context) return null;
  const prev = side === 'prev';
  const edge = prev
    ? segments.findIndex(s => s.original_start_ms === context.start_ms)
    : segments.findIndex(s => s.original_end_ms === context.end_ms);
  const seg = segments[edge + (prev ? -1 : 1)];
  if (edge < 0 || !seg || seg.text !== (prev ? context.previous : context.next)) return null;
  return { id: seg.id, sentence: seg.text, start_ms: seg.original_start_ms, end_ms: seg.original_end_ms };
}

// An adjacent fragment may itself be part of a longer thought. Rebase its
// UTF-16 offsets in the full sentence before asking about this occurrence.
export function inSentence(selection, context, segments) {
  const { source, text } = selection;
  const first = segments.findIndex(s => s.original_start_ms === context.start_ms);
  const index = segments.findIndex(s => s.id === source.id);
  if (first < 0 || index < first || source.end_ms > context.end_ms ||
      segments[index].text !== source.sentence) throw new Error('HTTP 409');
  const prefix = segments.slice(first, index).reduce((n, s) => n + s.text.trim().length + 1, 0);
  const leading = source.sentence.length - source.sentence.trimStart().length;
  const start = prefix + selection.start - leading;
  const end = start + text.length;
  if (context.sentence.slice(start, end) !== text) throw new Error('HTTP 409');
  return { text, sentence: context.sentence, start, end, example: false };
}

// Missing timings can occur anywhere, even between two timed words.
// A timestamp is unambiguous only if its earliest and latest matches agree.
function letters(text) {
  return text.replace(/[^\p{L}\p{N}]/gu, '').toLowerCase();
}

export function selectionWindow(context, words, selection) {
  if (selection?.source) {
    context = selection.source;
    const { id, start_ms, end_ms } = context;
    if (selection.text === context.sentence.trim()) return { id, start_ms, end_ms };
  }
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
  const timing = { start_ms: span[0].timing.start_ms, end_ms: span.at(-1).timing.end_ms };
  if (selection.source) timing.id = selection.source.id;
  return timing;
}
