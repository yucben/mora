"""Real study-host and offline Chromium. All study content is fictional."""

from copy import deepcopy
import gzip
import json
import re
import tempfile
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

from build_dictionary import HETERONYMS
from verify_e2e import CLIP_FIXTURES, SHOT_DIR, UI_DIR, create_fictional_clip
from verify_notes import session
from verify_theme import expect_theme


CAMBRIDGE = 'https://dictionary.cambridge.org/dictionary/english-chinese-simplified/'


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


def check_external_link(page, slug, label):
    link = page.get_by_test_id('word-cambridge')
    expect(link).to_have_accessible_name(label)
    expect(link).to_have_attribute('href', CAMBRIDGE + slug)
    before = page.url
    with page.context.expect_page() as opened:
        link.click()
    tab = opened.value
    tab.wait_for_load_state()
    assert tab.url == CAMBRIDGE + slug
    assert tab.evaluate('!window.opener && !document.referrer')
    tab.close()
    assert page.url == before
    expect(link).to_be_visible()


def main():
    assets = UI_DIR / 'assets'
    dictionary = (assets / 'dictionary.json').read_bytes()
    data = json.loads(dictionary)
    for word, readings in HETERONYMS.items():
        assert data[word][0] == [list(pair) for pair in readings], word
    combined = dictionary + (assets / 'dictionary.txt').read_bytes()
    print(f"{len(data)} forms, {sum(not row[1] for row in data.values())} headwords")
    print(f"Dictionary {len(dictionary)} bytes, gzip {len(gzip.compress(dictionary, 9))}")
    print(f"With licenses {len(combined)} bytes, gzip {len(gzip.compress(combined, 9))}")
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
            # Intercept the new tab before its first request leaves this browser.
            page.context.route("https://**/*", lambda route: route.fulfill(content_type="text/html", body="entry"))
            page.set_viewport_size({'width': 1024, 'height': 700})
            by_id = page.get_by_test_id
            page.evaluate('document.caretRangeFromPoint = undefined')
            page.keyboard.press('Control+2')
            by_id('segment-complete').check()
            by_id('dictation-input').fill('saved draft')

            page.keyboard.press('Control+3')
            sentence = by_id('deep-segment-text')
            expect(sentence).to_have_text('I was running late for an early meeting.')
            # A pending lookup must not reopen the card after changing stages.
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
            expect(by_id('word-cambridge')).to_have_attribute('href', CAMBRIDGE + 'running')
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
            by_id('word-replay').click()
            clock = by_id('waveform-time')
            progressed = re.compile(r'^00:0(?:0\.[1-9]|[1-9]\.)')
            expect(clock).to_have_text(progressed)
            check_external_link(page, 'an', '查剑桥词典 ↗')
            expect(page.locator('.transport-btn.is-playing')).to_have_count(0, timeout=1000)
            # The clock paints on the next frame after the transport button changes.
            page.evaluate("() => new Promise(requestAnimationFrame)")
            expect(clock).to_have_text(progressed)
            paused = clock.inner_text()
            check_external_link(page, 'an', '查剑桥词典 ↗')
            expect(clock).to_have_text(paused)
            page.keyboard.press('Control+Space')
            expect(page.locator('.transport-btn.is-playing')).to_be_visible()
            link = by_id('word-cambridge')
            link.dispatch_event('auxclick', {'button': 2})
            expect(page.locator('.transport-btn.is-playing')).to_be_visible()
            link.dispatch_event('auxclick', {'button': 1})
            expect(page.locator('.transport-btn.is-playing')).to_have_count(0, timeout=1000)
            expect(sentence).to_have_text('I was running late for an early meeting.')
            page.keyboard.press('Escape')
            page.emulate_media(color_scheme='light')
            expect_theme(page, 'system', 'light')
            by_id('theme').click()
            expect_theme(page, 'dark', 'dark')
            page.locator('#locale-toggle').click()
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
            expect(by_id('word-cambridge')).to_have_attribute('href', CAMBRIDGE + 'meant')
            page.keyboard.press('Escape')
            # A word can have multiple dictionary readings. Show the senses
            # together, without claiming to know which one the speaker used.
            for word, readings in [
                ('wind', [('wɪnd', '风'), ('waɪnd', '缠绕')]),
                ('live', [('lɪv', '居住'), ('laɪv', '直播')]),
                ('read', [('ɹiːd', '原形'), ('ɹɛd', '过去式')]),
                ('close', [('kloʊs', '靠近'), ('kloʊz', '关闭')]),
                ('lead', [('liːd', '带领'), ('lɛd', '铅')]),
            ]:
                example.evaluate('(el, word) => el.textContent = word', word)
                click_word(page, example, word)
                sounds = card.locator('.word-phonetics')
                for ipa, meaning in readings:
                    expect(sounds.get_by_text(re.compile(f'/{ipa}/.*{meaning}'))).to_be_visible()
                expect(by_id('word-cambridge')).to_have_attribute('href', CAMBRIDGE + word)
                page.keyboard.press('Escape')
            for word, slug in [('Don’t', 'don-t'), ("I'm", 'i-m'), ('went', 'went'), ('cats', 'cats'),
                               ('U.S.', 'us'), ('well-known', 'well-known')]:
                example.evaluate('(el, word) => el.textContent = "“" + word + "?” #extra"', word)
                click_word(page, example, 'S' if word == 'U.S.' else word)
                check_external_link(page, slug, 'Cambridge Dictionary ↗')
                if word == 'Don’t':
                    page.screenshot(path=SHOT_DIR / 'dictionary-dark-en.png')
                page.keyboard.press('Escape')
            page.locator('#locale-toggle').click()
            page.keyboard.press('Control+2')
            expect(by_id('segment-complete')).to_be_checked()
            expect(by_id('dictation-input')).to_have_value('saved draft')
            page.keyboard.press('Control+4')
            expect(card).to_have_count(0)
            assert '打算做某事' not in page.locator('body').inner_text()

            page.keyboard.press('Control+1')
            by_id('open-settings').click()
            sources = page.locator('#settings-dialog .dictionary-sources')
            expect(sources.locator('summary')).to_contain_text('词典来源与许可')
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
