"""Check theme changes against the local host, using only a synthetic clip."""

import json
import tempfile
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

from verify_e2e import CLIP_FIXTURES, SEG2_TEXT, SHOT_DIR, create_fictional_clip
from verify_notes import session


# WebView2 131 lacks document.activeViewTransition. The desktop CSP also
# rejects the repeated eval calls Playwright uses in wait_for_function.
def wait_for_theme(page):
    expect(page.locator("html:active-view-transition")).to_have_count(0)


def wait_for_reveal(page):
    return page.evaluate_handle("""async () => {
        while (document.documentElement.matches(':active-view-transition')) {
            const reveal = document.getAnimations().find(a =>
                a.effect.pseudoElement === '::view-transition-old(root)');
            if (reveal) return reveal;
            await new Promise(requestAnimationFrame);
        }
        throw Error("Missing circular theme reveal");
    }""")


def expect_theme(page, mode, resolved):
    root = page.locator("html")
    expect(root).to_have_attribute("data-theme", resolved)
    expect(root).to_have_attribute("data-theme-mode", mode)
    expect(root).to_have_css("color-scheme", resolved)
    checked = "true" if resolved == "dark" else "false"
    pressed = "true" if mode == "system" else "false"
    expect(page.get_by_test_id("theme")).to_have_attribute("aria-checked", checked)
    expect(page.get_by_test_id("theme-system")).to_have_attribute("aria-pressed", pressed)


def check_theme_reveal(page):
    wait_for_theme(page)
    button = page.get_by_test_id("theme")
    # Sample the background above the switch and in the opposite corner.
    x, y = button.evaluate("""el => {
        const rect = el.getBoundingClientRect();
        return [Math.round(rect.x + rect.width / 2), innerHeight - 4];
    }""")

    def pixels():
        return [page.screenshot(clip=dict(x=u, y=v, width=2, height=2)) for u, v in [(x, 2), (2, y)]]

    before = pixels()
    button.click()
    motion = wait_for_reveal(page)
    motion.evaluate("""reveal => {
        reveal.pause();
        reveal.currentTime = reveal.effect.getComputedTiming().activeDuration / 3;
    }""")
    during = pixels()
    motion.evaluate("reveal => reveal.play()")
    wait_for_theme(page)
    after = pixels()
    assert before[0] != after[0] and before[1] != after[1], "Theme did not reach both samples"
    assert during == [after[0], before[1]], "Expected new theme near switch and old theme in far corner"


def check_first_render(page, mode, resolved):
    # Hold the app module so startup code can't mask an incorrect first paint.
    pending = []
    page.route("**/app.js", pending.append, times=1)
    with page.expect_request("**/app.js"):
        page.reload(wait_until="commit")
    expect(page.locator("body")).to_be_visible()
    root = page.locator("html")
    expect(root).to_have_attribute("data-theme", resolved, timeout=1000)
    expect(root).to_have_attribute("data-theme-mode", mode, timeout=1000)
    expect(root).to_have_css("color-scheme", resolved)
    assert not page.locator("html:active-view-transition").count()
    background = page.locator("body").evaluate("el => getComputedStyle(el).backgroundColor")
    pending[0].continue_()
    page.wait_for_load_state("networkidle")
    expect_theme(page, mode, resolved)
    expect(page.locator("body")).to_have_css("background-color", background)
    return background


def check_preference(page):
    theme = page.locator("#theme")
    system = page.locator("#theme-system")
    page.emulate_media(color_scheme="dark")
    dark = check_first_render(page, "system", "dark")
    page.emulate_media(color_scheme="light")
    expect_theme(page, "system", "light")
    wait_for_theme(page)

    # Pin the current color and resume following without changing the palette.
    system.press("Enter")
    assert not page.locator("html:active-view-transition").count()
    expect_theme(page, "light", "light")
    expect(system).to_be_focused()
    page.keyboard.press("Space")
    assert not page.locator("html:active-view-transition").count()
    expect_theme(page, "system", "light")

    theme.press("Enter")
    expect_theme(page, "dark", "dark")
    expect(theme).to_be_focused()
    # Relabel the controls while following the system is queued, then pin dark again.
    theme.evaluate("""el => {
        document.getElementById('theme-system').click();
        document.getElementById('locale-toggle').click();
        el.click();
    }""")
    wait_for_theme(page)
    expect_theme(page, "dark", "dark")
    page.locator("#locale-toggle").click()
    assert page.evaluate("localStorage.getItem('mora.theme')") == "dark"
    assert check_first_render(page, "dark", "dark") == dark
    # Reverse before snapshot capture and again while the reveal is visible.
    theme.evaluate("el => { el.click(); el.click(); }")
    wait_for_theme(page)
    expect_theme(page, "dark", "dark")
    theme.click()
    wait_for_reveal(page)
    theme.click(force=True)  # Don't let Playwright wait out an overlay that blocks clicks.
    wait_for_theme(page)
    expect_theme(page, "dark", "dark")
    for color in ("light", "dark"):
        check_theme_reveal(page)
        expect_theme(page, color, color)
    theme.press("Space")
    page.emulate_media(color_scheme="dark")
    expect_theme(page, "light", "light")
    assert check_first_render(page, "light", "light") != dark
    system.click()
    expect_theme(page, "system", "dark")
    assert check_first_render(page, "system", "dark") == dark


def check_storage_blocked(page):
    page.add_init_script("""Object.defineProperty(window, 'localStorage', {
        get() { throw new DOMException("Blocked", "SecurityError"); }
    })""")
    page.emulate_media(color_scheme="light", reduced_motion="reduce")
    check_first_render(page, "system", "light")
    page.locator("#theme").click()
    assert not page.locator("html:active-view-transition").count()
    assert page.locator("#theme-controls").evaluate("el => el.getAnimations({subtree: true}).length") == 0
    expect_theme(page, "dark", "dark")
    expect(page.locator(".clip-row")).to_be_visible()
    page.emulate_media(reduced_motion="no-preference")
    page.evaluate("document.startViewTransition = undefined")
    page.locator("#theme").click()
    expect_theme(page, "light", "light")


# Composite the actual CSS paint stack in sRGB, including translucent token fills.
# Sample the most common opaque waveform bar pixel just above the baseline.
MEASURE = """(el, kind) => {
    const ctx = document.createElement('canvas').getContext('2d');
    const paint = color => {
        ctx.fillStyle = color;
        ctx.fillRect(0, 0, 1, 1);
    };
    const pixel = () => [...ctx.getImageData(0, 0, 1, 1).data];
    const css = getComputedStyle(el);
    const outside = ['outline', 'fill', 'outer-border'].includes(kind);
    const stack = [];
    for (let node = outside ? el.parentElement : el; node; node = node.parentElement) {
        const style = getComputedStyle(node);
        if (style.opacity !== '1' || style.backgroundImage !== 'none')
            throw Error('Unsupported layer on ' + node.tagName + '.' + node.className);
        stack.unshift(style.backgroundColor);
    }
    stack.forEach(paint);
    const bg = pixel();
    if (bg[3] !== 255) throw Error('No opaque background');
    let ink = kind === 'stroke' ? css.stroke : css.color;
    if (kind === 'placeholder') {
        ink = getComputedStyle(el, '::placeholder').color;
    } else if (kind === 'border' || kind === 'outer-border') {
        if (!parseFloat(css.borderTopWidth)) throw Error('Missing border');
        ink = css.borderTopColor;
    } else if (kind === 'outline') {
        if (!parseFloat(css.outlineWidth)) throw Error('Missing outline');
        ink = css.outlineColor;
    } else if (kind === 'fill') {
        ink = css.backgroundColor;
    } else if (kind === 'wave') {
        const pixels = el.getContext('2d').getImageData(0, el.height / 2 - 1, el.width, 1).data;
        const counts = new Map();
        for (let i = 0; i < pixels.length; i += 4) {
            if (pixels[i+3] !== 255) continue;
            const key = 'rgb(' + pixels.slice(i, i+3).join(',') + ')';
            counts.set(key, (counts.get(key) || 0) + 1);
        }
        const [color, count] = [...counts].sort((a, b) => b[1] - a[1])[0] || [];
        if (!(count > 10)) throw Error('Missing waveform bars');
        ink = color;
    }
    paint(ink);
    const large = parseFloat(css.fontSize) >= (Number(css.fontWeight) >= 700 ? 56/3 : 24);
    const text = kind === 'text' || kind === 'placeholder';
    return {fg: pixel().slice(0, 3), bg: bg.slice(0, 3), minimum: text && !large ? 4.5 : 3};
}"""


def luminance(rgb):
    linear = [v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in (c / 255 for c in rgb)]
    return sum(c * w for c, w in zip(linear, (0.2126, 0.7152, 0.0722)))


def capture(page, report, scene, *samples):
    waves = {}
    for theme in ("light", "dark"):
        page.emulate_media(color_scheme=theme)
        expect_theme(page, "system", theme)
        wait_for_theme(page)
        page.screenshot(path=SHOT_DIR / f"theme-{scene}-{theme}.png", animations="disabled")
        for sample in samples:
            selector, kind = (sample, "text") if isinstance(sample, str) else sample
            target = page.locator(selector).first
            expect(target).to_be_visible()
            colors = target.evaluate(MEASURE, kind)
            low, high = sorted(map(luminance, (colors["fg"], colors["bg"])))
            ratio = (high + 0.05) / (low + 0.05)
            report[f"{scene} {theme} {selector} {kind}"] = dict(colors, ratio=ratio)
            if kind == "wave":
                assert waves.get(selector) != colors["fg"], f"Idle waveform did not repaint: {selector}"
                waves[selector] = colors["fg"]


def check_playback(page):
    draft = SEG2_TEXT.replace("something ", "").replace("the ", "").replace("learns", "learn")
    editor = page.locator("#dictation-input")
    editor.fill(draft)
    editor.evaluate("el => el.setSelectionRange(8, 13)")
    play = page.locator("#play-toggle-btn")
    timer = page.locator("#waveform-time")
    play.click()
    expect(play).to_have_accessible_name("暂停")
    page.wait_for_function("document.querySelector('#waveform-time').textContent >= '00:00.3'")
    before = timer.inner_text()
    for control, mode, color in [("#theme", "light", "light"), ("#theme-system", "system", "dark")]:
        page.locator(control).click()
        expect_theme(page, mode, color)
        expect(editor).to_be_focused()
        expect(editor).to_have_value(draft)
        assert editor.evaluate("el => [el.selectionStart, el.selectionEnd]") == [8, 13]
    after = timer.inner_text()
    assert after >= before, (before, after)
    page.keyboard.type("X ")
    expect(editor).to_have_value(draft[:8] + "X " + draft[13:])
    expect(timer).not_to_have_text(after, timeout=1500)
    expect(play).to_have_accessible_name("暂停")
    play.click()
    page.mouse.move(0, 0)
    editor.fill(draft)
    editor.press("End")
    editor.press("Enter")
    expect(page.get_by_test_id("diff-verdict")).to_be_visible()


def check_scenes(page, report):
    page.locator("#reading-size").press("Shift+Tab")
    expect(page.locator("#theme-system")).to_be_focused()
    page.keyboard.press("Shift+Tab")
    expect(page.locator("#theme")).to_be_focused()
    controls = page.get_by_role("group", name="主题")
    expect(controls.get_by_role("switch")).to_have_accessible_name("深色模式")
    expect(controls.get_by_role("button")).to_have_accessible_name("跟随系统")
    capture(page, report, "library",
            ("#theme-system svg", "stroke"), ("#theme", "outline"), ("#theme", "outer-border"),
            ".clip-row-title", ".clip-row-source", ".stage-tab.is-active .stage-label",
            "#waveform-time", ("#play-toggle-btn", "icon"), ("#play-toggle-btn", "fill"), "#speed-pill")

    page.keyboard.press("Control+2")
    page.keyboard.press("Alt+ArrowRight")
    page.locator("#dictation-input").blur()
    capture(page, report, "blind", ("#dictation-input", "border"), ("#dictation-input", "placeholder"))
    check_playback(page)
    capture(page, report, "diff",
            "#dictation-input", ("#dictation-input", "outline"), "#grade-submit-btn",
            ".diff-head .muted-note", ".diff-tok.tier-green span", ".diff-tok.tier-amber span",
            ".diff-tok.tier-orange span", ".diff-tok.tier-red span")

    page.keyboard.press("Control+3")
    expect(page.locator(".weak-inline").first).to_be_visible()
    capture(page, report, "deep", ".deep-active-text", ".weak-inline", ".weak-form-note")
    page.get_by_test_id("save-note-btn").click()
    expect(page.get_by_test_id("status-message")).to_contain_text("已保存到学习笔记")
    page.get_by_test_id("open-notes-btn").click()
    expect(page.get_by_test_id("note-sentence")).to_be_visible()
    capture(page, report, "notes", "#notes-title", '[data-testid="note-source"]', '[data-testid="note-status"]')
    page.keyboard.press("Escape")

    page.keyboard.press("Control+4")
    capture(page, report, "recite", ".cue-text", ("#waveform-canvas", "wave"),
            ('[data-testid="envelope-native-canvas"]', "wave"))
    page.set_viewport_size({"width": 1024, "height": 700})
    page.locator("#locale-toggle").click()
    controls = page.get_by_role("group", name="Theme")
    expect(controls.get_by_role("switch")).to_have_accessible_name("Dark mode")
    expect(controls.get_by_role("button")).to_have_accessible_name("Follow system")
    page.keyboard.press("Control+k")
    capture(page, report, "palette-en", ".palette-item.is-active .palette-item-label", ".palette-item-group")


def main():
    SHOT_DIR.mkdir(parents=True, exist_ok=True)
    report = {}
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as driver:
        clips = Path(tmp) / "clips"
        create_fictional_clip(clips, CLIP_FIXTURES[0])
        with session(driver, clips) as page:
            check_preference(page)
            check_scenes(page, report)
            check_storage_blocked(page)
    (SHOT_DIR / "theme-contrast.json").write_text(json.dumps(report, indent=2) + "\n")
    for theme in ("light", "dark"):
        feedback = {tuple(row["fg"]) for key, row in report.items() if key.startswith(f"diff {theme} .diff-tok")}
        assert len(feedback) == 4, f"{theme} feedback colors collapsed: {feedback}"
    failures = {key: row for key, row in report.items() if row["ratio"] < row["minimum"]}
    assert not failures, failures
    print(f"Theme checks passed, {len(report)} contrast samples in {SHOT_DIR}")


if __name__ == "__main__":
    main()
