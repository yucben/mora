import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { lookupWord } from '../ui/dictionary.js';

const data = JSON.parse(readFileSync(new URL('../ui/assets/dictionary.json', import.meta.url)));
const read = (sentence, token, extra) => lookupWord({ sentence, start: sentence.indexOf(token), ...extra }, data);

test('dictionary entries resolve to a usable headword with American IPA', async () => {
  assert.ok(Object.keys(data).length > 20000);
  for (const [word, [ipa, lemma]] of Object.entries(data)) {
    assert.ok(ipa && data[lemma || word][2], word);
    assert.equal(data[lemma || word][1], '', word);
    if (Array.isArray(ipa)) {
      assert.ok(ipa.length >= 2, word);
      assert.equal(new Set(ipa.map(([sound]) => sound)).size, ipa.length, word);
      for (const [sound, meaning] of ipa) assert.ok(sound && meaning, word);
    }
  }
  for (const [word, expected] of Object.entries({
    ran: 'run', went: 'go', does: 'do', was: 'be', children: 'child', making: 'make',
  })) assert.equal((await read(word, word)).lemma, expected);
  assert.equal((await read('I’m here', '’m')).ipa, 'aɪm');
  assert.equal((await read('to', 'to')).ipa, 'tuː');
  assert.deepEqual((await read('constructorz', 'constructorz')).senses, []);
});

test('heteronyms pair each US pronunciation with its own meaning, including base forms', async () => {
  const wind = await read('Wind speed', 'Wind');
  assert.deepEqual(wind.ipa, [['wɪnd', 'n. 风'], ['waɪnd', 'v. 缠绕、上发条']]);
  assert.deepEqual((await read('Strong winds', 'winds')).lemmaIpa, wind.ipa);
  const past = await read('We read it yesterday.', 'read');
  assert.ok(past.ipa.some(([sound, meaning]) => sound === 'ɹɛd' && meaning.includes('过去式')));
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

test('Cambridge links use only the clicked word, including inflections and contractions', async () => {
  for (const [sentence, token, slug] of [
    ['An hour', 'An', 'an'],
    ['We were running late.', 'running', 'running'],
    ['They went home.', 'went', 'went'],
    ["Don't go!", "'t", 'don-t'],
    ['The U.S. team', 'S.', 'us'],
    ['Dr. Green', 'Dr', 'dr'],
    ['“Well‑known”', 'known', 'well-known'],
    ['A well-known story', 'well', 'well-known'],
    ['I’m here.', '’m', 'i-m'],
    ['“Cats?”#note/next', 'Cats', 'cats'],
    ['A glorpazoid appeared.', 'glorpazoid', 'glorpazoid'],
  ]) {
    const result = await read(sentence, token);
    assert.equal(result.cambridgeUrl, 'https://dictionary.cambridge.org/dictionary/english-chinese-simplified/' + slug);
  }
  assert.equal(await read('Cats?', '?'), null);
});

test('Cambridge spelling never replaces the clicked word in the offline dictionary', async () => {
  const text = 'The U.S. team is well-known.';
  assert.deepEqual((await read(text, 'S.')).senses, []);
  assert.match((await read('Call us.', 'us')).senses[0], /我们/);
  for (const part of ['well', 'known']) {
    const result = await read(text, part);
    const single = await read(part, part);
    assert.equal(result.word, part);
    assert.equal(result.start, text.indexOf(part));
    assert.equal(result.ipa, single.ipa);
    assert.deepEqual(result.senses, single.senses);
    assert.equal(result.cambridgeUrl, 'https://dictionary.cambridge.org/dictionary/english-chinese-simplified/well-known');
  }
});
