"""Rebuild the checked-in offline dictionary. No downloads at build or runtime.

Download ecdict.csv and cmudict.dict from the exact revisions listed in
ui/assets/dictionary.txt, then run python3 scripts/build_dictionary.py DIR
with the directory containing those files. Only these inputs are required.
"""

import csv
import hashlib
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parents[1]
PHONES = dict(zip(
    "AA AE AH AO AW AY B CH D DH EH ER EY F G HH IH IY JH K L M N NG OW OY P R S SH T TH UH UW V W Y Z ZH".split(),
    "ɑ æ ʌ ɔ aʊ aɪ b tʃ d ð ɛ ɝ eɪ f ɡ h ɪ iː dʒ k l m n ŋ oʊ ɔɪ p ɹ s ʃ t θ ʊ uː v w j z ʒ".split(),
    strict=True,
))
# Approximate syllable boundaries for stress placement using legal English onsets.
ONSETS = set("bl bɹ dɹ fl fɹ ɡl ɡɹ kl kɹ kw pl pɹ sk sl sm sn sp st sw ʃɹ tɹ tw θɹ spl spɹ stɹ skɹ skw".split())


def ipa(phones):
    vowels = [i for i, p in enumerate(phones) if p[-1].isdigit()]
    sounds = [PHONES[p.rstrip('012')] for p in phones]
    for index, i in enumerate(vowels):
        phone = phones[i]
        sounds[i] = {'AH0': 'ə', 'ER0': 'ɚ', 'IY0': 'i', 'UW0': 'u'}.get(phone, sounds[i])
        if len(vowels) > 1 and phone[-1] != '0':
            start = 0
            if index:
                start = vowels[index - 1] + 1
                while start < i and (sounds[start] == 'ŋ' or
                                     (i - start > 1 and ''.join(sounds[start:i]) not in ONSETS)):
                    start += 1
            sounds[start] = ('ˈ' if phone[-1] == '1' else 'ˌ') + sounds[start]
    return ''.join(sounds)


def verified(path, digest):
    if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
        raise ValueError(f"Unexpected dictionary revision: {path}")
    return path.open(encoding='utf-8', newline='')


# CMUdict's variant order does not determine the intended meaning. Pair the
# readings of common heteronyms with short usage labels for offline lookup.
HETERONYMS = {
    'bass': [('beɪs', 'n. 低音、低音部'), ('bæs', 'n. 鲈鱼')],
    'bow': [('boʊ', 'n. 弓、蝴蝶结'), ('baʊ', 'v. 鞠躬')],
    'close': [('kloʊs', 'adj. 靠近的、亲密的'), ('kloʊz', 'v. 关闭')],
    'lead': [('liːd', 'v. 带领'), ('lɛd', 'n. 铅')],
    'live': [('lɪv', 'v. 居住、生活'), ('laɪv', 'adj. 直播的、活的')],
    'read': [('ɹiːd', '原形、现在时'), ('ɹɛd', '过去式、过去分词')],
    'record': [('ˈɹɛkɚd', 'n. 记录、唱片'), ('ɹəˈkɔɹd', 'v. 录音、记下')],
    'tear': [('tɪɹ', 'n. 眼泪'), ('tɛɹ', 'v. 撕裂')],
    'tears': [('tɪɹz', 'n. 眼泪'), ('tɛɹz', 'v. 撕裂')],
    'use': [('juːs', 'n. 用途、用法'), ('juːz', 'v. 使用')],
    'wind': [('wɪnd', 'n. 风'), ('waɪnd', 'v. 缠绕、上发条')],
    'winds': [('wɪndz', 'n. 风'), ('waɪndz', 'v. 缠绕、上发条')],
}


def pronunciations(directory):
    # Prefer citation forms over weak forms for isolated function words.
    result = {'a': 'eɪ', 'and': 'ænd', 'the': 'ðiː', 'steadying': 'ˈstɛdiɪŋ'}
    with verified(directory / 'cmudict.dict', '81917843c7f44ce2b094ac63873c2c7a4cf802040792c455ba3ca406891c3d22') as src:
        for line in src:
            word, *phones = line.partition('#')[0].split()
            if re.fullmatch("[a-z]+(?:'[a-z]+)?", word) and word not in result:
                result[word] = ipa(phones)
    result.update(HETERONYMS)
    return result


# Lead with the everyday use of frequent ambiguous words and contractions.
GLOSSES = {
    'may': ['aux. 可能；可以', 'n. 五月'],
    'hmm': ['interj. 嗯，表示思考或犹豫'],
    'as': ['prep. 作为', 'conj. 当……时；因为', 'adv. 同样地'],
    'just': ['adv. 刚刚；只；正好', 'adj. 公正的'],
    'very': ['adv. 非常', 'adj. 正是那个'],
    'right': ['adj. 正确的；右边的', 'adv. 正好；立即', 'n. 右边；权利'],
    'good': ['adj. 好的；合适的；擅长的', 'n. 益处'],
    'well': ['adv. 好；充分地', 'interj. 嗯；好吧', 'adj. 健康的', 'n. 井'],
    'still': ['adv. 仍然；还', 'adj. 静止的；安静的'],
    'might': ['aux. 可能；也许', 'n. 力量'], 'cat': ['n. 猫'],
    'keep': ['v. 保持；保留；继续；遵守'], 'time': ['n. 时间；时候；次数', 'v. 计时'],
    'gonna': ['going to 的口语形式，表示将要'], 'wanna': ['want to 的口语形式，表示想要'],
    'gotta': ['got to 的口语形式，表示得做某事'], "you'll": ['you will 的缩写'],
    'a': ['不定冠词，表示“一个”或“某个”。后面的词读音以辅音开头，如 a book（一本书）。'],
    'an': ['不定冠词，表示“一个”或“某个”。后面的词读音以元音开头，如 an hour（一小时）。'],
    'the': ['定冠词，特指双方都知道的人或事物。'],
    'to': ['prep. 到；向；给', '放在动词原形前，构成不定式'],
    'be': ['v. 是；在；处于', 'aux. 构成进行时或被动语态'],
    'run': ['v. 跑；行驶；运转；经营', 'n. 跑步；一段连续的时间'],
    'mean': ['v. 意思是；意味着；打算', 'adj. 刻薄的；吝啬的', 'n. 平均数'],
    'will': ['aux. 将；愿意', 'n. 意志；遗嘱'], 'can': ['aux. 能；可以', 'n. 罐头；罐子'],
    'do': ['v. 做；完成', 'aux. 构成疑问或否定，也可表示强调'],
    'like': ['v. 喜欢', 'prep. 像；例如'], 'get': ['v. 得到；到达；变得；理解'],
    'go': ['v. 去；离开；进展', 'n. 尝试'], 'take': ['v. 拿；带走；花费；接受'],
    'have': ['v. 有；吃；经历', 'aux. 构成完成时'],
    "it's": ['it is 或 it has 的缩写'], "there's": ['there is 或 there has 的缩写'],
    "i'm": ['I am 的缩写'], "i'd": ['I would 或 I had 的缩写'],
    "don't": ['do not 的缩写'], "can't": ['cannot 的缩写'],
}


def senses(translation):
    result = []
    for line in translation.replace(r'\r', '').split(r'\n'):
        line = line.strip()
        if not line or '[' in line or not re.search('[一-龥]', line):
            continue
        if len(line) > 45 and not re.search('[（(]', line):
            line = '；'.join(re.split('[,;；] *', line)[:5])
        result.append(line)
    return result[:4]


def build(directory):
    us = pronunciations(directory)
    words = {}
    roots = {}
    with verified(directory / 'ecdict.csv', 'd1ecbdf9ee2b920afb6f430ca6b6bb9f559588cf0dff86e04bd255f9390843cc') as src:
        for row in csv.DictReader(src):
            word = row['word'].lower()
            if word not in us:
                continue
            forms = dict(part.split(':', 1) for part in row['exchange'].split('/') if ':' in part)
            if forms.get('0') and forms['0'] != word:
                roots[word] = forms['0'].lower()
            common = any(0 < int(row[k] or 0) <= 10000 for k in ['bnc', 'frq'])
            if common or row['oxford'] or "'" in word:
                gloss = senses(row['translation'])
                if gloss:
                    words[word] = gloss
    words.update(GLOSSES)
    roots.update(does='do', gotten='get')
    roots.update(dict.fromkeys('am is are was were been being'.split(), 'be'))
    # Rows are [US IPA or list of (IPA, usage), lemma (empty when identical), ...senses].
    # Keep inflections even when they lack an independent dictionary sense.
    rows = {word: [us[word], '', *gloss] for word, gloss in words.items()}
    for word, root in roots.items():
        if root in words and root not in roots:
            rows[word] = [us[word], root, *words.get(word, [])]
    return rows


if __name__ == '__main__':
    entries = build(Path(sys.argv[1]))
    target = HERE / 'ui/assets/dictionary.json'
    with target.open('w', encoding='utf-8', newline='\n') as out:
        lines = [json.dumps(w) + ':' + json.dumps(entries[w], ensure_ascii=False, separators=(',', ':'))
                 for w in sorted(entries)]
        out.write('{\n' + ',\n'.join(lines) + '\n}\n')
    print(f"{len(entries)} forms, {sum(not v[1] for v in entries.values())} headwords")
