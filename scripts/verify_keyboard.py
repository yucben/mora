"""Check keyboard focus and command execution against a disposable Study Library."""

import re
import tempfile
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

from verify_e2e import CLIP_FIXTURES, create_fictional_clip
from verify_notes import session


FIRST, SECOND = CLIP_FIXTURES[:2]
COMMENT = "Listen for the weak vowel in for."


def check_palette_actions(page, clips):
    by, press = page.get_by_test_id, page.keyboard.press
    writes = []

    def watch(request):
        if request.method == "DELETE" or request.url.endswith("/slice"):
            writes.append((request.method, request.url))

    page.on("request", watch)
    by("stage-tab-3").click()
    by("blindspot-phrase-input").fill("Thanks for")
    by("blindspot-note-input").fill(COMMENT)
    by("blindspot-submit-btn").click()
    expect(by("blindspot-list")).to_contain_text(COMMENT)
    path = clips / FIRST["id"] / "blindspots.md"
    saved = path.read_bytes()
    assert COMMENT.encode() in saved

    # Closing the palette restores focus. A held Enter must not activate
    # the restored Delete button when the operating system repeats the key.
    remove = page.locator('[data-testid^="delete-blindspot-"]').first
    remove.focus()
    press("Control+k")
    press("Shift+Tab")
    by("cmd-palette-input").fill("0.7")
    page.keyboard.down("Enter")
    expect(by("speed-pill")).to_have_text("0.7x")
    expect(remove).to_be_focused()
    page.keyboard.down("Enter")
    page.keyboard.down("Enter")
    page.keyboard.up("Enter")
    page.wait_for_load_state("networkidle")
    assert not writes, writes
    assert path.read_bytes() == saved

    # The last focusable action deletes a Blind Spot in Deep and creates a Clip in Select.
    for stage in (3, 1):
        expect(by(f"stage-view-{stage}")).to_be_visible()
        by("cmd-palette-trigger").click()
        for key in ("Shift+Tab", "Tab", "Shift+Tab"):
            press(key)
            expect(by("cmd-palette-input")).to_be_focused()
        press("Enter")
        expect(by("cmd-palette")).to_be_hidden()
        expect(by("stage-view-1")).to_be_visible()
    assert not writes, writes
    assert path.read_bytes() == saved
    expect(page.locator(".clip-row")).to_have_count(2)


def check_pending_actions(page, clips):
    item = page.get_by_test_id
    path = clips / FIRST["id"] / "blindspots.md"
    saved = path.read_bytes()
    writes = []
    pending = []
    detail = page.url + "api/clips/" + SECOND["id"]

    def watch(request):
        if request.method == "DELETE" or (
            request.method == "POST" and request.url.endswith(("/notes", "/slice", "/blindspots"))
        ):
            writes.append(request.url)

    page.on("request", watch)
    page.route(detail, pending.append)
    item("blindspot-phrase-input").fill("uncommitted")
    page.keyboard.press("Control+k")
    with page.expect_request(detail):
        page.locator(f'[data-command-id="clip-{SECOND["id"]}"]').click()
    expect(item("stage-view-3")).to_have_attribute("inert", "")
    page.keyboard.press("Control+s")
    # Even a delayed handler that bypasses inert must not commit to the old clip.
    item("blindspot-submit-btn").dispatch_event("click")
    page.locator('[data-testid^="delete-blindspot-"]').first.dispatch_event("click")
    pending.pop().fulfill(status=503, json={"error": "unavailable"})
    expect(item("stage-view-3")).not_to_have_attribute("inert", "")
    expect(item("blindspot-phrase-input")).to_have_value("uncommitted")
    expect(item("blindspot-list")).to_contain_text(COMMENT)

    item("stage-tab-1").click()
    item("slice-title-input").fill("Edit on the first clip")
    with page.expect_request(detail):
        item("clip-item-" + SECOND["id"]).click()
    expect(page.locator(".stage1-detail")).to_have_attribute("inert", "")
    item("slice-form").evaluate("form => form.requestSubmit()")
    pending.pop().continue_()
    expect(item("active-clip-badge")).to_contain_text(SECOND["title"])
    expect(item("slice-title-input")).to_be_editable()
    assert not writes, writes
    assert path.read_bytes() == saved


def check_commands(page):
    by, press = page.get_by_test_id, page.keyboard.press
    search = by("cmd-palette-input")
    options = by("cmd-palette-list")

    def selected(command):
        item = options.get_by_role("option", selected=True)
        expect(item).to_have_attribute("data-command-id", command)
        expect(item).to_be_in_viewport(ratio=0.99)
        expect(search).to_have_attribute("aria-activedescendant", item.get_attribute("id"))
        expect(search).to_be_focused()

    # Reopen over a stationary pointer. Only real movement should change selection.
    press("Control+k")
    page.locator('[data-command-id="stage-4"]').hover()
    selected("stage-4")
    press("Escape")
    press("Control+k")
    selected("stage-1")
    press("ArrowUp")
    selected("clip-" + SECOND["id"])
    press("ArrowDown")
    selected("stage-1")
    press("ArrowDown")
    selected("stage-2")
    press("Enter")
    expect(by("dictation-input")).to_be_focused()

    press("Control+k")
    search.fill("zzzz-no-command")
    expect(options.get_by_role("option")).to_have_count(0)
    assert search.get_attribute("aria-activedescendant") is None
    press("Enter")
    expect(search).to_be_focused()
    search.fill("0.7")
    selected("speed-0.7")
    page.locator('[data-command-id="speed-0.7"]').click()
    expect(by("speed-pill")).to_have_text("0.7x")
    expect(by("dictation-input")).to_be_focused()


def check_navigation(page):
    by, press = page.get_by_test_id, page.keyboard.press
    by("dictation-input").fill("Thanks")
    press("Control+k")
    press("Escape")
    expect(by("dictation-input")).to_be_focused()
    press("Tab")
    expect(by("play-toggle-btn")).to_have_class(re.compile("is-playing"))
    expect(by("dictation-input")).to_be_focused()
    expect(by("dictation-input")).to_have_value("Thanks")

    by("stage-tab-3").click()
    for _ in range(16):
        press("Tab")
        if by("segment-complete").evaluate("el => el === document.activeElement"):
            break
    expect(by("segment-complete")).to_be_focused()
    expect(by("play-toggle-btn")).not_to_have_class(re.compile("is-playing"))
    by("stage-tab-1").click()

    # Escape dismisses only the palette, even inside another editing flow.
    by("toggle-import-btn").click()
    press("Control+k")
    press("Escape")
    expect(by("yt-url-input")).to_be_focused()
    press("Escape")
    expect(by("yt-url-input")).to_be_hidden()


def check_slice(page):
    by, press = page.get_by_test_id, page.keyboard.press
    title = by("slice-title-input")
    title.fill("Topic 1")
    press("Shift+Tab")
    press("Shift+Tab")
    for field, arrow, values in (("start", "ArrowDown", ("2", "3")),
                                 ("end", "ArrowUp", ("3", "2"))):
        select = by(f"slice-{field}-select")
        for value in values:
            press(arrow)
            expect(select).to_be_focused()
            expect(select).to_have_value(value)
            expect(title).to_have_value("Topic 1")
            expect(by("active-clip-badge")).to_contain_text(FIRST["title"])
        press("Tab")
    expect(by("slice-start-select")).to_have_value("2")
    by("clip-item-" + FIRST["id"]).focus()
    press("ArrowDown")
    expect(by("active-clip-badge")).to_contain_text(SECOND["title"])


def main():
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as driver:
        clips = Path(tmp) / "clips"
        for fixture in (FIRST, SECOND):
            create_fictional_clip(clips, fixture)
        with session(driver, clips) as page:
            check_palette_actions(page, clips)
            page.set_viewport_size({"width": 800, "height": 540})
            page.get_by_test_id("locale-toggle").click()
            page.locator("#reading-size").select_option("large")
            check_commands(page)
            check_navigation(page)
            check_slice(page)
        with session(driver, clips) as page:
            page.get_by_test_id("stage-tab-3").click()
            expect(page.get_by_test_id("blindspot-list")).to_contain_text(COMMENT)
            check_pending_actions(page, clips)
    print("Keyboard navigation, palette actions and Blind Spot persistence passed.")


if __name__ == "__main__":
    main()
