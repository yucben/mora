// Offline English-to-Chinese lookup. No lesson text enters an asset request.
const recordings = new Set(['go', 'late', 'mean', 'run', 'running', 'you']);
let loaded;

function dictionary() {
  loaded ??= fetch('/assets/dictionary.json').then(response => {
    if (!response.ok) throw new Error('Missing dictionary');
    return response.json();
  }).catch(error => {
    loaded = null;
    throw error;
  });
  return loaded;
}

// Match the first word in any inflection, the rest literally. Keep ambiguous
// phrasal verbs under dictionary senses instead of claiming a contextual gloss.
const context = new Map(Object.entries({
  'run late': '进度落后，赶不上原定时间',
  'run out of': '用完了，耗尽了',
  'keep it together': '稳住自己，保持镇定',
  'look forward to': '期待，盼望',
  'take care of': '照顾，处理',
  'in front of': '在……前面',
  'a lot of': '许多，大量',
  'a couple of': '两个，几个',
  'as soon as': '一……就……',
  'in order to': '为了',
  'by the way': '顺便说一句',
  'on time': '准时',
  'on schedule': '按计划，按时',
  'at least': '至少',
  'right away': '马上，立刻',
  'all of a sudden': '突然',
  'get rid of': '摆脱，去掉',
  'end up': '最后落得，结果是',
  'give up': '放弃',
  'find out': '弄清楚，发现',
  'figure out': '想明白，弄懂',
  'hang on a second': '稍等一下',
  'pay attention to': '注意，留意',
  'in spite of': '尽管',
  'instead of': '代替，而非',
  'because of': '因为，由于',
  'make sure': '确认，确保',
  'of course': '当然',
  'for example': '例如',
  'a little bit': '一点儿',
  'come up with': '想出，提出',
  'turn out to be': '结果是，原来是',
}));
const phrases = new Map(Object.entries({
  'mean to': '打算做某事；对某人刻薄',
  'so far': '到目前为止；这么远',
  'as long as': '只要；与……一样久',
  'take off': '起飞；脱下；迅速走红',
  'look up': '查阅；抬头看；好转',
  'pick up': '拿起；接人；学会；好转',
  'turn down': '拒绝；调低',
  'work out': '锻炼；解决；进展顺利',
  'break down': '出故障；崩溃；分解',
  'look after': '照顾；照看',
  'come across': '偶遇；给人某种印象',
  'get up': '起床；站起来',
  'put off': '推迟；使反感',
  'settle down': '安静下来；定居',
  'get over': '克服；恢复过来',
  'show up': '出现；露面',
  'go on': '继续；发生',
  'bring up': '提起；抚养',
  'get along': '相处；应付',
  'take over': '接管；接手',
  'take out': '取出；带出去；办理',
  'turn on': '打开；突然攻击',
  'turn off': '关掉；拐离；使失去兴趣',
  'give in': '让步；屈服',
  'run into': '偶遇；撞上；遇到困难',
  'hold on': '稍等；抓紧；坚持',
  'make up': '编造；组成；和好；化妆',
  'break up': '分手；解散；信号断断续续',
  'put up with': '容忍，忍受',
  'watch out': '当心，留神',
  'check out': '查看；退房；结账',
}));

function entry(data, key) {
  return Object.hasOwn(data, key) ? data[key] : [];
}

function phraseAt(data, text, tokens, index) {
  for (let length = 4; length >= 2; length--) {
    for (let i = Math.max(0, index - length + 1); i <= index && i + length <= tokens.length; i++) {
      const chunk = tokens.slice(i, i + length);
      const last = chunk.at(-1);
      const surface = text.slice(chunk[0].index, last.index + last[0].length);
      if (/[^a-zA-Z\s]/.test(surface)) continue;
      const keys = chunk.map(token => token[0].toLowerCase());
      keys[0] = entry(data, keys[0])[1] || keys[0];
      const name = keys.join(' ');
      const meaning = context.get(name) || phrases.get(name);
      if (!meaning) continue;
      // "What does it mean to you?" differs from "I meant to call".
      if (name === 'mean to') {
        const following = tokens[i + length];
        if (!following || text.slice(last.index + last[0].length, following.index).trim()) continue;
        const [, root, ...gloss] = entry(data, following[0].toLowerCase());
        if (root || !gloss.some(g => /^v[it]?\./.test(g))) continue;
      }
      return { text: surface, meaning, contextual: context.has(name) };
    }
  }
  return null;
}

export async function lookupWord({ sentence, start, previous, next }, data) {
  const prefix = previous ? previous + ' ' : '';
  const text = prefix + sentence + (next ? ' ' + next : '');
  const tokens = [...text.matchAll(/[a-z]+(?:['’][a-z]+)*/gi)];
  const offset = start + prefix.length;
  const index = tokens.findIndex(m => m.index <= offset && offset < m.index + m[0].length);
  if (index < 0) return null;
  data ??= await dictionary();
  const word = tokens[index][0];
  const key = word.toLowerCase().replaceAll('’', "'");
  const [ipa, root, ...own] = entry(data, key);
  const lemma = root || key;
  const [lemmaIpa, , ...senses] = entry(data, lemma);
  return {
    word, lemma, ipa, lemmaIpa, senses, surfaceSenses: root ? own : [],
    phrase: phraseAt(data, text, tokens, index),
    start: tokens[index].index - prefix.length,
  };
}

let active;

export function stopWord() {
  const playing = active;
  active = null;
  if (playing?.recording) playing.recording.pause();
  if (playing?.utterance) window.speechSynthesis.cancel();
}

export async function pronounce(word, status) {
  stopWord();
  const request = {};
  active = request;
  const key = word.toLowerCase();
  if (recordings.has(key)) {
    const recording = new Audio('/assets/En-us-' + key + '.ogg');
    request.recording = recording;
    try {
      await recording.play();
      if (active === request) status('recording');
      return;
    } catch {
      if (active !== request) return;
    }
  }
  const synth = window.speechSynthesis;
  const voice = synth?.getVoices().find(v => v.localService && /^en[-_]us$/i.test(v.lang));
  if (!voice) return status('unavailable');
  const speech = new SpeechSynthesisUtterance(word);
  request.utterance = speech;
  speech.voice = voice;
  speech.lang = 'en-US';
  speech.onerror = () => {
    if (active === request) status('unavailable');
  };
  status('system');
  synth.speak(speech);
}
