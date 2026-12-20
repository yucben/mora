import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { lookupWord, pronounce, stopWord } from '../ui/dictionary.js';

const data = JSON.parse(readFileSync(new URL('../ui/assets/dictionary.json', import.meta.url)));
const read = (sentence, token, extra) => lookupWord({ sentence, start: sentence.indexOf(token), ...extra }, data);

test('dictionary entries resolve to a usable headword with American IPA', async () => {
  assert.ok(Object.keys(data).length > 20000);
  for (const [word, [ipa, lemma]] of Object.entries(data)) {
    assert.ok(ipa && data[lemma || word][2], word);
    assert.equal(data[lemma || word][1], '', word);
  }
  for (const [word, expected] of Object.entries({
    ran: 'run', went: 'go', does: 'do', was: 'be', children: 'child', making: 'make',
  })) assert.equal((await read(word, word)).lemma, expected);
  assert.equal((await read('I’m here', '’m')).ipa, 'aɪm');
  assert.equal((await read('to', 'to')).ipa, 'tuː');
  assert.deepEqual((await read('constructorz', 'constructorz')).senses, []);
});

test('articles explain their use in Chinese, including when to use an', async () => {
  assert.match((await read('An hour', 'An')).senses[0], /不定冠词.*一个.*元音.*an hour/);
  assert.match((await read('a book', 'a')).senses[0], /不定冠词.*辅音/);
  assert.match((await read('the book', 'the')).senses[0], /^定冠词/);
});

test('phrases match the clicked occurrence across speech boundaries but stop at punctuation', async () => {
  const word = await read('I was running', 'running', { next: 'late for work.' });
  assert.equal(word.lemma, 'run');
  assert.equal(word.ipa, 'ˈɹʌnɪŋ');
  assert.equal(word.lemmaIpa, 'ɹʌn');
  assert.equal(word.phrase.text, 'running late');
  assert.equal(word.phrase.contextual, true);
  assert.match(word.senses[0], /跑/);
  assert.equal((await read('late', 'late', { previous: 'I was running' })).phrase.text, 'running late');
  assert.equal((await read('run and run late', 'run')).phrase, null);
  assert.equal((await read('I went running.', 'running', { next: 'Late again?' })).phrase, null);
  assert.match((await read('I meant to call you', 'meant')).phrase.meaning, /打算做某事/);
  const ambiguous = (await read('He was mean to people', 'mean')).phrase;
  assert.equal(ambiguous.contextual, false);
  assert.match(ambiguous.meaning, /刻薄/);
  assert.equal((await read('What does it mean to you?', 'mean')).phrase, null);
  assert.equal((await read('She looked up.', 'up')).phrase.contextual, false);
  assert.equal((await read('I ran out of time', 'of')).phrase.text, 'ran out of');
});

test('an unavailable recording falls back only to local American English', async () => {
  let spoken, cancelled = false;
  const voices = [{lang: 'en-US', localService: false}, {lang: 'en-GB', localService: true}];
  globalThis.Audio = class { play() { return Promise.reject(); } pause() {} };
  globalThis.window = { speechSynthesis: {
    speak: speech => { spoken = speech; },
    getVoices: () => voices,
    cancel: () => { cancelled = true; },
  }};
  globalThis.SpeechSynthesisUtterance = class { constructor(text) { this.text = text; } };
  const messages = [];
  await pronounce('run', status => messages.push(status));
  assert.deepEqual(messages, ['unavailable']);
  assert.equal(spoken, undefined);
  voices.push({ lang: 'en-US', localService: true });
  await pronounce('run', status => messages.push(status));
  assert.equal(spoken.text, 'run');
  assert.equal(spoken.voice, voices.at(-1));
  assert.equal(messages.at(-1), 'system');
  stopWord();
  assert.ok(cancelled);
});
