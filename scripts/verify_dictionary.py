"""Real study-host and offline Chromium. All study content is fictional."""

from copy import deepcopy
import gzip
import json
import re
import tempfile
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

from verify_e2e import CLIP_FIXTURES, SHOT_DIR, UI_DIR, create_fictional_clip
from verify_notes import session


def click_word(page, block, token):
    point = block.evaluate("""(block, token) => {
        const walker = document.createTreeWalker(block, NodeFilter.SHOW_TEXT);
        while (walker.nextNode()) {
            const i = walker.currentNode.data.indexOf(token);
            if (i < 0) continue;
            const range = document.createRange();
            range.setStart(walker.currentNode, i);
            range.setEnd(walker.currentNode, i + token.length);
            const { x, y, width, height } = range.getBoundingClientRect();
            return [x + width / 2, y + height / 2];
        }
    }""", token)
    assert point, token
    page.mouse.click(*point)


def main():
    assets = UI_DIR / 'assets'
    dictionary = (assets / 'dictionary.json').read_bytes()
    data = json.loads(dictionary)
    recordings = sorted(assets.glob('En-us-*.ogg'))
    combined = dictionary + (assets / 'dictionary.txt').read_bytes() + b''.join(f.read_bytes() for f in recordings)
    print(f"{len(data)} forms, {sum(not row[1] for row in data.values())} headwords")
    print(f"Dictionary {len(dictionary)} bytes, gzip {len(gzip.compress(dictionary, 9))}")
    print(f"With licenses + {len(recordings)} recordings {len(combined)} bytes, gzip {len(gzip.compress(combined, 9))}")
    text = ' '.join(seg['text'] for clip in CLIP_FIXTURES for seg in clip['segments'])
    words = re.findall("[a-z]+(?:'[a-z]+)*", text.lower())
    missing = [w for w in words if w not in data]
    print(f"Synthetic fixture tokens covered {len(words) - len(missing)}/{len(words)}, missing {missing}")
    SHOT_DIR.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as driver:
        clips = Path(tmp) / 'clips'
        clip = deepcopy(CLIP_FIXTURES[0])
        clip['segments'][0]['text'] = 'I was running'
        clip['segments'][1]['text'] = 'late for an early meeting.'
        create_fictional_clip(clips, clip)
        with session(driver, clips) as page:
            page.set_viewport_size({'width': 1024, 'height': 700})
            by_id = page.get_by_test_id
            page.evaluate('document.caretRangeFromPoint = undefined')
            durations = page.evaluate("""async files => {
                const context = new AudioContext();
                const durations = [];
                for (const file of files) {
                    const response = await fetch('/assets/' + file);
                    const audio = await context.decodeAudioData(await response.arrayBuffer());
                    durations.push([file, audio.duration]);
                }
                await context.close();
                return durations;
            }""", [f.name for f in recordings])
            assert len(durations) == 6 and all(duration > 0.1 for _, duration in durations)
            print("Decoded", durations)
            page.keyboard.press('Control+3')
            sentence = by_id('deep-segment-text')
            expect(sentence).to_have_text('I was running late for an early meeting.')
            # A pending lookup must never reopen or speak after changing stages.
            delayed = []
            page.route("**/assets/dictionary.json", lambda route: delayed.append(route))
            with page.expect_request('**/assets/dictionary.json'):
                click_word(page, sentence, 'running')
            page.keyboard.press('Control+2')
            with page.expect_response('**/assets/dictionary.json'):
                delayed.pop().continue_()
            page.unroute("**/assets/dictionary.json")
            card = by_id('word-card')
            expect(card).to_have_count(0)
            page.keyboard.press('Control+3')
            expect(sentence).to_have_text('I was running late for an early meeting.')
            click_word(page, sentence, 'running')
            expect(card).to_be_visible()
            expect(card).to_contain_text('running late')
            expect(card).to_contain_text('语境义')
            expect(card).to_contain_text('词典义')
            expect(card).to_contain_text('/ɹʌn/')
            expect(card).to_contain_text('/ˈɹʌnɪŋ/')
            page.screenshot(path=SHOT_DIR / 'dictionary.png')
            with page.expect_response('**/assets/En-us-running.ogg') as event:
                by_id('word-play').click()
            assert event.value.ok and event.value.headers['content-type'] == 'audio/ogg'
            expect(card).to_contain_text('美式真人录音')
            by_id('word-replay').click()
            expect(page.locator('.transport-btn.is-playing')).to_be_visible()
            expect(card.get_by_text('一段连续的时间')).to_be_hidden()
            by_id('word-details').click()
            expect(card.get_by_text('一段连续的时间')).to_be_visible()
            page.screenshot(path=SHOT_DIR / 'dictionary-expanded.png')
            expect(card.locator('details')).to_have_count(0)
            page.keyboard.press('Control+2')
            expect(card).to_have_count(0)
            assert 'running' not in page.locator('body').inner_text()
            page.keyboard.press('Control+3')
            expect(sentence).to_have_text('I was running late for an early meeting.')
            click_word(page, sentence, 'an')
            expect(card).to_contain_text('不定冠词')
            expect(card).to_contain_text('元音')
            expect(by_id('word-details')).to_have_count(0)
            expect(by_id('word-question')).to_be_visible()
            page.screenshot(path=SHOT_DIR / 'dictionary-an.png')
            page.keyboard.press('Escape')
            example = page.locator('[data-study-example]').last
            page.evaluate("""() => {
                const node = document.createElement('p');
                node.dataset.studyExample = '';
                node.textContent = 'I meant to call you.';
                document.querySelector('#deep-context-card').append(node);
            }""")
            click_word(page, example, 'meant')
            expect(card).to_contain_text('打算做某事')
            expect(by_id('word-replay')).to_have_count(0)
            page.evaluate("""() => {
                Object.defineProperty(window, "speechSynthesis", {value: {
                    getVoices: () => [{lang: 'en-US', localService: false}],
                    speak() { throw Error('remote voice selected'); }
                }});
            }""")
            by_id('word-play').click()
            expect(card).to_contain_text('设备上没有可用的美式语音')
            page.keyboard.press('Control+4')
            expect(card).to_have_count(0)
            assert '打算做某事' not in page.locator('body').inner_text()

            page.keyboard.press('Control+1')
            by_id('open-settings').click()
            sources = page.locator('#settings-dialog .dictionary-sources')
            expect(sources.locator('summary')).to_contain_text('词典与录音')
            expect(sources).to_have_js_property('open', False)
            with page.expect_response('**/assets/dictionary.txt'):
                sources.locator('summary').click()
            expect(sources.locator('.word-licenses')).to_have_text((assets / 'dictionary.txt').read_text())
            page.screenshot(path=SHOT_DIR / 'dictionary-sources.png')
            sources.locator('summary').click()
            expect(sources.locator('.word-licenses')).to_be_hidden()
    print('Dictionary verification passed.')


if __name__ == '__main__':
    main()
