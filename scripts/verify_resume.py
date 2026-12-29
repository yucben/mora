"""Exercise pending clip opens, feedback, and two-tab draft recovery on an isolated host."""
import tempfile
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

from verify_e2e import CHROME_BIN, CLIP_FIXTURES, create_fictional_clip
from verify_ranges import host


A, B = CLIP_FIXTURES
C = dict(B, id="cedar", title="Cedar")


def pending_open(page, base, action="click"):
    pending = []
    detail = base + "/api/clips/" + B["id"]
    page.route(detail, pending.append, times=1)
    item = page.get_by_test_id
    with page.expect_request(detail):
        item("clip-item-" + B["id"]).click()
    if action == "click":
        item("start-blind-btn").click()
        expect(item("start-blind-btn")).to_have_attribute("aria-busy", "true")
    else:
        page.keyboard.press("Control+2")
    expect(item("dictation-input")).to_have_count(0)
    return pending.pop()


def verify_selection(page, base):
    item = page.get_by_test_id
    title = page.locator("#topbar-clip-title")
    field = item("dictation-input")
    audio = []
    page.on("request", lambda r: audio.append(r.url) if "/audio.wav" in r.url else None)
    page.keyboard.press("Control+2")
    field.fill("Keep this draft")
    page.keyboard.press("Control+1")
    route = pending_open(page, base)
    item("start-blind-btn").click()  # Repeated starts must not replay twice.
    expect(item("play-toggle-btn")).to_be_disabled()
    page.keyboard.press("Control+Space")
    page.keyboard.press("Alt+[")
    page.locator("#waveform-canvas-wrap").click()
    page.keyboard.press("Control+k")
    for command in ("replay", "play-pause", "rewind", "chorusing", "record", "play-self"):
        option = page.locator(f'[data-command-id="{command}"]')
        expect(option).to_have_attribute("aria-disabled", "true")
        option.dispatch_event("click")  # Even a synthetic activation cannot replace the queued start.
    page.keyboard.press("Escape")
    page.keyboard.press("Control+2")
    assert not audio
    with page.expect_response("**/audio.wav*"):
        route.continue_()
    field.fill("A")
    page.keyboard.press("Control+1")
    item("resume-" + A["id"]).click()
    expect(field).to_have_value("Keep this draft")
    assert len(audio) == 1 and "/clips/" + B["id"] + "/" in audio[0], audio

    page.keyboard.press("Control+1")
    route = pending_open(page, base)
    item("clip-item-" + C["id"]).click()
    expect(title).to_have_text(C["title"])
    with page.expect_response(route.request.url):
        route.continue_()
    expect(item("stage-view-1")).to_be_visible()
    expect(title).to_have_text(C["title"])

    route = pending_open(page, base)
    route.fulfill(status=503, json={"error": "busy"})
    expect(item("status-message")).to_contain_text("503")
    expect(title).to_have_text(C["title"])
    item("clip-item-" + B["id"]).click()
    expect(title).to_have_text(B["title"])
    expect(item("stage-view-1")).to_be_visible()
    item("clip-item-" + A["id"]).click()
    expect(title).to_have_text(A["title"])
    pending_open(page, base, "keyboard").continue_()
    expect(field).to_have_value("A")
    assert len(audio) == 1


def verify_palette_switch(page, base):
    """No cached playback, old-clip recording, or automatic microphone on arrival."""
    item = page.get_by_test_id
    press = page.keyboard.press
    page.evaluate("""() => {
      window.started = [];
      AudioBufferSourceNode.prototype.start = () => started.push('audio');
      navigator.mediaDevices.getUserMedia = async () => {
        started.push('mic');
        throw Error('Unexpected microphone request');
      };
    }""")
    sound_requests = []
    page.on("request", lambda r: sound_requests.append(r.url) if "/audio.wav" in r.url else None)
    url = base + "/api/clips/" + B["id"]
    for stage, controls in [
        (4, [item("record-btn"), page.locator("#play-native-btn"), item("chorusing-toggle")]),
        (3, [item("play-sentence"), item("play-selection")]),
        (2, []),
    ]:
        press(f"Control+{stage}")
        if stage == 2:
            item("dictation-input").fill("Keep this draft")
        if stage == 3:
            expect(item("play-sentence")).to_be_enabled()
        held = []
        page.route(url, held.append, times=1)
        press("Control+k")
        with page.expect_request(url):
            page.locator(f'[data-command-id="clip-{B["id"]}"]').click()
        for control in [item("play-toggle-btn"), item("next-seg-btn"), *controls]:
            expect(control).to_be_disabled()
        if stage == 2:
            item("dictation-input").press("Tab")
            press("Control+4")
        for key in ("Control+Space", "Alt+r", "Alt+c", "Alt+m"):
            press(key)
        page.locator("#waveform-canvas-wrap").click()
        if stage != 2:
            held.pop().fulfill(status=503, json={"error": "busy"})
            expect(item("play-toggle-btn")).to_be_enabled()
        else:
            expect(item("dictation-input")).not_to_be_editable()
            expect(item("dictation-input")).to_have_value("Keep this draft")
            held.pop().continue_()
            expect(page.locator("#topbar-clip-title")).to_have_text(B["title"])
            expect(item("record-btn")).to_be_enabled()
        for control in controls:
            expect(control).to_be_enabled()
        assert not sound_requests and not page.evaluate("started")


def verify_feedback(page, _base):
    item = page.get_by_test_id
    field = item("dictation-input")
    answer = A["segments"][0]["text"]
    page.keyboard.press("Control+2")
    field.fill(answer)
    field.press("Enter")
    expect(item("diff-verdict")).to_contain_text("100%")
    page.keyboard.press("Control+3")
    page.keyboard.press("Control+2")
    expect(field).to_have_value(answer)
    expect(item("diff-output")).not_to_contain_text("harbor")
    field.press("Enter")
    expect(item("segment-counter")).to_have_text("02/04")
    page.keyboard.press("Alt+ArrowLeft")
    expect(field).to_have_value("")

    field.fill("Thanks")
    field.press("Enter")
    expect(item("diff-output")).to_contain_text("harbor")
    item("unlock-btn").click()
    item("unlock-btn").click()
    expect(page.locator("body")).not_to_contain_text("harbor")
    item("toggle-feedback").click()
    expect(item("diff-output")).to_contain_text("harbor")
    field.fill(answer)
    expect(item("diff-output")).to_be_empty()
    pending = []
    page.route("**/grade", pending.append, times=1)
    with page.expect_request("**/grade"):
        field.press("Enter")
    field.fill("Another try")
    with page.expect_event("requestfinished", predicate=lambda r: r.url.endswith("/grade")):
        pending.pop().continue_()
    page.evaluate("new Promise(requestAnimationFrame)")
    expect(item("diff-output")).to_be_empty()
    page.reload(wait_until="networkidle")
    expect(field).to_have_value("Another try")


def verify_tabs(page, base):
    page.keyboard.press("Control+2")
    item = page.get_by_test_id
    field = item("dictation-input")
    field.fill("There")
    other = page.context.new_page()
    other.goto(base, wait_until="networkidle")
    remote = other.get_by_test_id("dictation-input")
    expect(remote).to_have_value("There")
    remote.fill("There was a crowd")
    expect(field).to_have_value("There was a crowd")
    other.keyboard.press("Alt+ArrowRight")
    remote.fill("A different segment")
    other.keyboard.press("Alt+ArrowLeft")
    expect(field).to_have_value("There was a crowd")

    dialogs = []

    def accept_reload(dialog):
        dialogs.append(dialog.type)
        dialog.accept()

    # A committed edit arrives while the other tab's IME is composing.
    for keep in (True, False):
        field.dispatch_event("compositionstart")
        field.fill("This tab")
        remote.fill("Other tab")
        other.wait_for_function("""() => Object.values(localStorage).includes(JSON.stringify('Other tab'))""")
        field.dispatch_event("compositionend")
        expect(item("draft-other")).to_have_text("Other tab")
        if keep:
            page.keyboard.press("Alt+ArrowRight")
            expect(item("draft-conflict")).to_be_hidden()
        page.on("dialog", accept_reload)
        page.reload(wait_until="networkidle")
        page.remove_listener("dialog", accept_reload)
        assert dialogs == ["beforeunload"]
        dialogs.clear()
        if keep:
            field.press("End")
            with page.expect_event("dialog") as leaving:
                page.close(run_before_unload=True)
            assert leaving.value.type == "beforeunload"
            leaving.value.dismiss()
            page.keyboard.press("Alt+ArrowLeft")
        expect(field).to_have_value("This tab")
        expect(item("draft-other")).to_have_text("Other tab")
        field.press("Tab")
        expect(item("draft-keep")).to_be_focused()
        if not keep:
            page.keyboard.press("Tab")
            expect(item("draft-use")).to_be_focused()
        page.keyboard.press("Enter")
        expect(item("draft-conflict")).to_be_hidden()
        expected = "This tab" if keep else "Other tab"
        expect(field).to_have_value(expected)
        expect(remote).to_have_value(expected)
        remote.fill("New round")
        expect(field).to_have_value("New round")
    other.close()
    field.press("End")
    field.press("Space")
    page.on("dialog", accept_reload)
    page.reload(wait_until="networkidle")
    assert not dialogs
    expect(field).to_have_value("New round ")


def verify_pending_writes(page, base):
    """Stop both tabs at the same revision without racing wall-clock timers."""
    page.keyboard.press("Control+2")
    item = page.get_by_test_id
    field = item("dictation-input")
    field.fill("Original")
    page.wait_for_function("() => Object.keys(localStorage).some(k => k.includes('.draft.'))")
    other = page.context.new_page()
    other.goto(base, wait_until="networkidle")
    remote = other.get_by_test_id("dictation-input")
    expect(remote).to_have_value("Original")

    def lock():
        page.evaluate("""() => new Promise(acquired => {
          window.draftKey = Object.keys(localStorage).find(k => k.includes('.draft.'));
          navigator.locks.request(draftKey, () => new Promise(release => {
            window.releaseDraft = release;
            acquired();
          }));
        })""")

    lock()
    field.fill("Local")
    page.wait_for_function("async () => (await navigator.locks.query()).pending.length === 1")
    remote.fill("Remote")
    page.wait_for_function("async () => (await navigator.locks.query()).pending.length === 2")
    page.evaluate("releaseDraft()")
    expect(field).to_have_value("Local")
    expect(remote).to_have_value("Remote")
    expect(other.get_by_test_id("draft-other")).to_have_text("Local")
    other.get_by_test_id("draft-use").click()
    expect(remote).to_have_value("Local")

    # Close the writer first, then try to leave the other tab before its
    # queued write can discover the conflict. Remount that editor while waiting.
    lock()
    field.fill("Flushed on pagehide")
    remote.fill("Still typing")
    page.wait_for_function("async () => (await navigator.locks.query()).pending.length === 2")
    page.evaluate("window.dispatchEvent(new PageTransitionEvent('pagehide'))")
    remote.press("End")
    with other.expect_event("dialog") as leaving:
        other.close(run_before_unload=True)
    assert leaving.value.type == "beforeunload"
    leaving.value.dismiss()
    other.keyboard.press("Control+3")
    expect(other.get_by_test_id("stage-view-3")).to_be_visible()
    other.keyboard.press("Control+2")
    expect(remote).to_have_value("Still typing")
    expect(other.get_by_test_id("draft-conflict")).to_be_hidden()
    page.evaluate("releaseDraft()")
    expect(other.get_by_test_id("draft-conflict")).to_be_visible()
    expect(other.get_by_test_id("draft-other")).to_have_text("Flushed on pagehide")
    expect(other.get_by_test_id("grade-submit-btn")).to_be_disabled()
    expect(remote).to_have_value("Still typing")
    other.get_by_test_id("draft-use").click()
    expect(remote).to_have_value("Flushed on pagehide")
    expect(other.get_by_test_id("grade-submit-btn")).to_be_enabled()

    lock()
    field.fill("Unfinished")
    page.keyboard.press("Alt+ArrowRight")
    expect(field).to_have_value("")
    page.keyboard.press("Alt+ArrowLeft")
    expect(field).to_have_value("Unfinished")
    field.fill("")
    page.evaluate("releaseDraft()")
    expect(remote).to_have_value("")
    answer = A["segments"][0]["text"]
    field.fill(answer)
    expect(remote).to_have_value(answer)
    lock()
    with page.expect_response("**/grade"):
        field.press("Enter")
    page.wait_for_function("async () => (await navigator.locks.query()).pending.length === 1")
    field.fill("Before close")
    page.evaluate("releaseDraft()")
    expect(remote).to_have_value("Before close")
    expect(item("diff-output")).to_be_empty()

    # A correct result that arrives after a peer edited the answer must
    # neither clear that edit nor carry the old verdict across stages.
    field.fill(answer)
    expect(remote).to_have_value(answer)
    pending = []
    page.route("**/grade", pending.append, times=1)
    with page.expect_request("**/grade"):
        field.press("Enter")
    remote.fill("New answer in peer")
    expect(field).to_have_value("New answer in peer")
    with page.expect_event("requestfinished", predicate=lambda r: r.url.endswith("/grade")):
        pending.pop().continue_()
    page.keyboard.press("Control+3")
    page.keyboard.press("Control+2")
    expect(field).to_have_value("New answer in peer")
    expect(item("diff-output")).to_be_empty()

    lock()
    remote.fill("Close immediately")
    other.close()
    expect(field).to_have_value("Close immediately")
    page.evaluate("releaseDraft()")
    page.reload(wait_until="networkidle")
    expect(field).to_have_value("Close immediately")

    lock()
    field.fill("Pending before deletion")
    page.keyboard.press("Control+1")
    item("trash-" + A["id"]).click()
    expect(item("clip-item-" + A["id"])).to_have_count(0)
    item("toggle-trash").click()
    item("empty-trash").click()
    item("confirm-empty-trash").click()
    expect(item("restore-" + A["id"])).to_have_count(0)
    page.evaluate("() => { releaseDraft(); return navigator.locks.request(draftKey, () => {}); }")
    assert page.evaluate("localStorage.getItem(draftKey)") is None


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as pw:
        root = Path(tmp)
        for fixture in (A, B, C):
            create_fictional_clip(root, fixture)
        with host(root) as (base, _), pw.chromium.launch(executable_path=CHROME_BIN or None) as browser:
            for run in (verify_selection, verify_palette_switch, verify_feedback, verify_tabs, verify_pending_writes):
                with browser.new_context() as context:
                    errors = []
                    context.on("weberror", lambda err: errors.append(str(err.error)))
                    page = context.new_page()
                    page.goto(base, wait_until="networkidle")
                    run(page, base)
                    assert not errors, errors
                    print("PASS", run.__name__)
