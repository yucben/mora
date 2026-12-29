"""Check independent Study Note actions through the local host and two tabs."""
import tempfile
from pathlib import Path

from playwright.sync_api import expect, sync_playwright
from verify_e2e import CLIP_FIXTURES, create_fictional_clip
from verify_notes import session


def saved_notes(page):
    return page.request.get(page.url + "api/notes").json()["notes"]


def check_retry(page, committed, reload=False):
    button = page.get_by_test_id("save-note-btn")
    notice = page.get_by_test_id("status-message")
    page.get_by_test_id("stage-tab-3").click()
    before = len(saved_notes(page))

    def lose_response(route):
        if committed:
            assert route.fetch().status == 201
        route.abort("connectionreset")

    page.route("**/segments/*/notes", lose_response, times=1)
    button.click()
    expect(notice).to_contain_text("再点保存")
    assert len(saved_notes(page)) == before + int(committed)
    if reload:
        page.reload(wait_until="networkidle")
        page.get_by_test_id("stage-tab-3").click()
    button.click()
    expect(notice).to_contain_text("已保存")
    assert len(saved_notes(page)) == before + 1, "Retry created a duplicate Study Note"
    with page.expect_response("**/segments/*/notes"):
        button.click()
    assert len(saved_notes(page)) == before + 2, "Deliberate repeated save was ignored"


def lose_committed_response(route):
    assert route.fetch().status == 201
    route.abort("connectionreset")


def check_late_sentence(page):
    by_id = page.get_by_test_id
    endpoint = "**/segments/*/notes"
    before = len(saved_notes(page))
    page.route("**/segments/1/coach", lambda r: r.fulfill(status=503, json={"error": "busy"}), times=1)
    by_id("stage-tab-3").click()
    expect(by_id("coach-weak-forms")).to_contain_text("精解教练暂不可用")
    page.route(endpoint, lose_committed_response, times=1)
    with page.expect_request(endpoint) as first:
        by_id("save-note-btn").click()
    expect(by_id("status-message")).to_contain_text("再点保存")
    assert "sentence" not in first.value.post_data_json
    assert len(saved_notes(page)) == before + 1

    page.reload(wait_until="networkidle")
    by_id("stage-tab-3").click()
    expect(by_id("coach-weak-forms").locator(".weak-form-item").first).to_be_visible()
    with page.expect_response(endpoint) as retry:
        by_id("save-note-btn").click()
    assert retry.value.status == 201
    payload = retry.value.request.post_data_json
    assert payload["sentence"] == CLIP_FIXTURES[0]["segments"][0]["text"]
    assert payload["save_id"] == first.value.post_data_json["save_id"]
    expect(by_id("status-message")).to_contain_text("已保存")
    assert len(saved_notes(page)) == before + 1


def check_delete_pending(page, reload=False):
    by_id = page.get_by_test_id
    endpoint = "**/segments/*/notes"
    pending = "Object.keys(sessionStorage).filter(k => k.startsWith('mora.noteSave.v1.'))"
    before = {note["id"] for note in saved_notes(page)}
    page.route(endpoint, lose_committed_response, times=1)
    with page.expect_request(endpoint) as first:
        by_id("save-note-btn").click()
    expect(by_id("status-message")).to_contain_text("再点保存")
    deleted, = {note["id"] for note in saved_notes(page)} - before
    assert len(page.evaluate(pending)) == 1
    if reload:
        page.reload(wait_until="networkidle")
        by_id("stage-tab-3").click()
    by_id("open-notes-btn").click()
    card = page.locator(f'[data-note-id="{deleted}"]')
    card.get_by_test_id("note-delete-btn").click()
    if not reload:
        assert "再点保存" in by_id("status-message").text_content()
    card.get_by_test_id("note-confirm-delete-btn").click()
    expect(card).to_have_count(0)
    assert not page.evaluate(pending)
    assert "再点保存" not in by_id("status-message").text_content()
    by_id("close-notes-btn").click()
    with page.expect_response(endpoint) as fresh:
        by_id("save-note-btn").click()
    assert fresh.value.status == 201
    assert fresh.value.request.post_data_json["save_id"] != first.value.post_data_json["save_id"]
    assert fresh.value.json()["id"] != deleted
    assert {note["id"] for note in saved_notes(page)} == before | {fresh.value.json()["id"]}


def check_interleaved(page, reload=False):
    by_id = page.get_by_test_id
    endpoint = "**/segments/*/notes"
    before = len(saved_notes(page))
    by_id("stage-tab-3").click()

    def save(message):
        with page.expect_request(endpoint) as request:
            by_id("save-note-btn").click()
        expect(by_id("status-message")).to_contain_text(message)
        if message == "已保存":
            assert request.value.response().status == 201
        return request.value.post_data_json["save_id"]

    page.route(endpoint, lose_committed_response, times=1)
    first = save("再点保存")
    page.keyboard.press("Alt+ArrowRight")
    expect(by_id("deep-segment-text")).to_have_text(CLIP_FIXTURES[0]["segments"][1]["text"])
    page.route(endpoint, lambda route: route.fulfill(status=409), times=1)
    rejected = save("409")
    assert save("已保存") != rejected, "A rejected operation reused its identifier"
    page.keyboard.press("Alt+ArrowLeft")
    expect(by_id("deep-segment-text")).to_have_text(CLIP_FIXTURES[0]["segments"][0]["text"])
    if reload:
        # Automatic lesson text can change without the learner editing the draft.
        def late_translation(route):
            lesson = route.fetch().json()
            route.fulfill(json={**lesson, "translation": "迟到的译文"})

        page.route("**/segments/1/coach", late_translation, times=1)
        page.reload(wait_until="networkidle")
        by_id("stage-tab-3").click()
        expect(page.locator(".note-translation")).to_have_text("迟到的译文")
    assert save("已保存") == first, "Saving a different note forgot the pending retry"
    assert len(saved_notes(page)) == before + 2
    assert save("已保存") != first, "Deliberate repeated save reused the retry"
    assert len(saved_notes(page)) == before + 3


def check_conflict(page):
    first = page.get_by_test_id
    first("stage-tab-3").click()
    first("save-note-btn").click()
    expect(first("status-message")).to_contain_text("已保存")
    with page.expect_popup() as popup:
        page.evaluate("window.open(location.href, '_blank'); undefined")
    peer = popup.value
    peer.wait_for_load_state("networkidle")
    second = peer.get_by_test_id
    second("locale-toggle").click()
    for tab in (first, second):
        tab("open-notes-btn").click()
        expect(tab("note-comment")).to_have_value("")
    first("note-comment").fill("Listen to for")
    second("note-comment").fill("Stress on meeting")
    first("note-update-btn").click()
    expect(first("note-feedback")).to_have_text("已保存更改")
    with peer.expect_response("**/api/notes/*") as edit:
        second("note-update-btn").click()
    assert edit.value.status == 409, "A stale comment silently replaced a newer one"
    expect(second("note-current-comment")).to_have_value("Listen to for")
    expect(second("note-comment")).to_have_value("Stress on meeting")
    expect(second("note-save-mine")).to_have_text("Replace with my draft")
    assert saved_notes(page)[0]["comment"] == "Listen to for"

    # A third edit during conflict resolution must be checked again.
    first("note-comment").fill("Listen once more")
    first("note-update-btn").click()
    expect(first("note-feedback")).to_have_text("已保存更改")
    second("note-save-mine").click()
    expect(second("note-current-comment")).to_have_value("Listen once more")
    second("note-save-mine").click()
    expect(second("note-feedback")).to_have_text("Changes saved")
    assert saved_notes(page)[0]["comment"] == "Stress on meeting"

    first("note-comment").fill("My unfinished draft")
    first("note-update-btn").click()
    expect(first("note-use-current")).to_have_text("使用已保存的评论")
    first("note-use-current").click()
    expect(first("note-comment")).to_have_value("Stress on meeting")
    expect(first("note-update-btn")).to_be_disabled()

    # A status conflict must not publish or discard the unrelated draft.
    first("note-status").select_option("mastered")
    second("note-status").select_option("reviewing")
    second("note-comment").fill("Keep my comment")
    first("note-update-btn").click()
    expect(first("note-feedback")).to_have_text("已保存更改")
    with peer.expect_response("**/api/notes/*") as edit:
        second("note-update-btn").click()
    assert edit.value.status == 409
    expect(second("note-current-status")).to_contain_text("Mastered")
    expect(second("note-current-comment")).to_have_count(0)
    expect(second("note-status")).to_have_value("reviewing")
    expect(second("note-use-current")).to_have_text("Use saved status")
    assert saved_notes(page)[0]["comment"] == "Stress on meeting"
    second("note-use-current").click()
    expect(second("note-status")).to_have_value("mastered")
    expect(second("note-comment")).to_have_value("Keep my comment")
    second("note-update-btn").click()
    expect(second("note-feedback")).to_have_text("Changes saved")

    # Edits to distinct fields merge in either order.
    first("note-status").select_option("reviewing")
    first("note-update-btn").click()
    expect(first("note-comment")).to_have_value("Keep my comment")
    second("note-comment").fill("Saved elsewhere")
    second("note-update-btn").click()
    expect(second("note-status")).to_have_value("reviewing")

    second("note-status").select_option("mastered")
    second("note-update-btn").click()
    expect(second("note-feedback")).to_have_text("Changes saved")
    first("note-comment").fill("My version")
    first("note-status").select_option("pending")
    first("note-update-btn").click()
    expect(first("note-current-comment")).to_have_value("Saved elsewhere")
    expect(first("note-current-status")).to_contain_text("已掌握")
    expect(first("note-use-current")).to_have_text("使用已保存的评论和状态")
    first("note-save-mine").click()
    expect(first("note-feedback")).to_have_text("已保存更改")
    note = saved_notes(page)[0]
    assert (note["comment"], note["status"]) == ("My version", "pending")
    peer.close()


def main():
    with sync_playwright() as driver, tempfile.TemporaryDirectory() as tmp:
        clips = Path(tmp) / "clips"
        create_fictional_clip(clips, CLIP_FIXTURES[0])
        with session(driver, clips) as page:
            check_conflict(page)
        with session(driver, clips) as page:
            check_late_sentence(page)
            check_delete_pending(page)
            check_delete_pending(page, reload=True)
            check_retry(page, committed=True)
            check_retry(page, committed=False)
            check_retry(page, committed=True, reload=True)
            check_interleaved(page, reload=True)
            page.evaluate("""Object.defineProperty(window, 'sessionStorage', {
                get() { throw new Error('Storage disabled'); }
            })""")
            check_interleaved(page)
    print("PASS independent Study Note edits, retry after a lost response and deliberate repeat")


if __name__ == "__main__":
    main()
