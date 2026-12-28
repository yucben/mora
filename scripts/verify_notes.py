"""Save a sentence, restore the clip, empty Trash and replay offline after restart."""

import io
import subprocess
import tempfile
import wave
from contextlib import contextmanager
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

from verify_e2e import (
    CHROME_BIN, CLIP_FIXTURES, HOST_BIN, SAMPLE_RATE, SEG2_TEXT, SHOT_DIR, UI_DIR,
    create_fictional_clip, free_port, wait_health,
)


@contextmanager
def session(driver, clips):
    # A new port and browser process rule out a cached page, profile or audio buffer.
    port = free_port()
    origin = f"http://127.0.0.1:{port}"
    proc = subprocess.Popen([
        HOST_BIN, "--host", "127.0.0.1", "--port", str(port),
        "--data-dir", clips, "--ui-dir", UI_DIR,
    ])
    try:
        wait_health(origin)
        browser = driver.chromium.launch(headless=True, executable_path=CHROME_BIN or None)
        try:
            page = browser.new_page(viewport={"width": 1280, "height": 800})
            errors = []
            page.on("pageerror", lambda e: errors.append(str(e)))

            def local_only(route):
                if route.request.url.startswith(origin + "/"):
                    route.continue_()
                else:
                    errors.append(route.request.url)
                    route.abort()

            page.route("https://**/*", local_only)
            page.route("http://**/*", local_only)
            page.goto(origin, wait_until="networkidle")
            yield page
            assert not errors, errors
        finally:
            browser.close()
    finally:
        proc.terminate()
        proc.wait(timeout=6)


def select_text(sentence, phrase):
    sentence.evaluate("""(el, phrase) => {
        // Weak-form highlights can split a phrase across DOM text nodes.
        const offset = el.textContent.indexOf(phrase);
        const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
        const range = document.createRange();
        let pos = 0;
        while (walker.nextNode()) {
            const node = walker.currentNode;
            const end = pos + node.length;
            if (pos <= offset && offset < end) range.setStart(node, offset - pos);
            if (offset + phrase.length <= end) {
                range.setEnd(node, offset + phrase.length - pos);
                break;
            }
            pos = end;
        }
        const selection = window.getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
    }""", phrase)


def verify_note_entry(driver, clips):
    sentence = "For me, forgetting is easy."
    translation = "对我来说，遗忘很容易。"
    clip = {
        **CLIP_FIXTURES[0], "duration_ms": 6200,
        "segments": [
            dict(id=1, text=sentence, original_start_ms=0, original_end_ms=2500, translation=translation),
            dict(id=2, text="I cook for him and for her.", original_start_ms=2700, original_end_ms=6000),
        ],
        "words": [
            dict(text="For", start_ms=10, end_ms=250),
            dict(text="for", start_ms=3200, end_ms=3360),
            dict(text="for", start_ms=4810, end_ms=5030),
        ],
    }
    create_fictional_clip(clips, clip)
    with wave.open(str(clips / clip["id"] / "audio.wav")) as src:
        expected_audio = src.readframes(2500 * SAMPLE_RATE // 1000)

    with session(driver, clips) as page:
        by_id = page.get_by_test_id
        page.keyboard.press("Control+3")
        active = by_id("deep-segment-text")
        expect(active).to_have_text(sentence)
        weak = by_id("coach-weak-forms").locator(".weak-form-phrase", has_text="for")
        editor = by_id("new-note-comment")
        # The selected text in the comment must not replace the pinned expression.
        for origin, focus in [(active, "editor"), (None, "editor"), (active, "checkbox"),
                              (None, "highlight"), (weak, "highlight")]:
            if origin is not None:
                select_text(origin, "For" if origin is active else "for")
                expect(by_id("play-selection")).to_be_visible()
            by_id("note-options").click()
            comment = f"我的理解 · {focus}"
            editor.fill(comment)
            if focus == "checkbox":
                by_id("include-explanation").first.check()
            elif focus == "highlight":
                editor.press("Shift+Home")
            with page.expect_response("**/segments/1/notes", timeout=5000) as saved:
                page.keyboard.press("Control+s")
            assert saved.value.status == 201
            note = saved.value.json()
            assert note["comment"] == comment and bool(note["explanations"]) == (focus == "checkbox")
            assert note["selected_text"] == ("For" if origin is not None else sentence)
            assert not note["example"] and note["sentence"] == sentence and note["translation"] == translation
            expect(editor).to_have_value("")
            with wave.open(str(clips / ".study-notes" / note["id"] / "audio.wav")) as wav:
                assert wav.readframes(wav.getnframes()) == expected_audio

        # Tab through the checkboxes into the editor. Focusing a textarea
        # removes the native selection before the first keystroke.
        options = by_id("note-options")
        save = by_id("save-note-btn")
        options.click()
        # Pointer selection leaves focus on the page, not on the summary.
        active.click(position={"x": 2, "y": 2})
        select_text(active, "forgetting")
        expect(save).to_have_text("保存选文")
        page.keyboard.press("Tab")
        expect(options).to_be_focused()
        for _ in range(page.locator("#note-options input").count() + 2):
            page.keyboard.press("Tab")
            if editor.evaluate("el => el === document.activeElement"):
                break
        expect(editor).to_be_focused()
        page.keyboard.type("gerund")
        expect(save).to_have_text("保存选文")
        with page.expect_response("**/segments/1/notes") as saved:
            page.keyboard.press("Control+s")
        note = saved.value.json()
        assert note["selected_text"] == "forgetting" and note["comment"] == "gerund"
        expect(editor).to_have_value("")

        # Clearing a selection or closing the options must release the pin.
        select_text(active, "forgetting")
        options.click()
        expect(save).to_have_text("保存选文")
        active.click(position={"x": 2, "y": 2})
        expect(save).to_have_text("保存整句")
        select_text(active, "easy")
        editor.click()
        expect(save).to_have_text("保存选文")
        options.click()
        expect(save).to_have_text("保存整句")

        # The weak-form list deduplicates repeated words. Require an explicit
        # occurrence in the sentence instead of attaching an arbitrary timestamp.
        page.keyboard.press("Alt+ArrowRight")
        expect(active).to_have_text(clip["segments"][1]["text"])
        select_text(weak, "for")
        expect(by_id("save-note-btn")).to_be_disabled()
        expect(by_id("play-selection")).to_be_hidden()
        page.keyboard.press("Control+s")
        expect(by_id("status-message")).to_contain_text("原句")
        options.click()
        editor.fill("第二个 for")
        expect(save).to_be_disabled()
        page.keyboard.press("Control+s")
        expect(save).to_be_disabled()
        expect(editor).to_have_value("第二个 for")
        expect(by_id("status-message")).to_contain_text("原句")
        select_text(active.locator(".weak-inline", has_text="for").last, "for")
        expect(save).to_be_enabled()
        with page.expect_response("**/segments/2/passage.wav?*") as replay:
            by_id("play-selection").click()
        assert replay.value.ok and "start_ms=4810&end_ms=5030" in replay.value.url
        by_id("blindspot-note-input").fill("单独的盲点备注")
        page.keyboard.press("Control+s")
        by_id("open-notes-btn").click()
        expect(by_id("note-item")).to_have_count(6)
        by_id("note-comment").first.focus()
        page.keyboard.press("Control+s")
        assert len(page.request.get(page.url + "api/notes").json()["notes"]) == 6

    with session(driver, clips) as page:
        page.get_by_test_id("open-notes-btn").click()
        expect(page.get_by_test_id("note-play-btn")).to_have_count(6)
    print("PASS note shortcuts, unique weak-form audio, ambiguous words and unrelated fields")


def main():
    fixture = CLIP_FIXTURES[0]
    phrase = "keep it together"
    comment = "注意连读，跟着原声再读一次。"
    SHOT_DIR.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as driver:
        verify_note_entry(driver, Path(tmp) / "entry")
        clips = Path(tmp) / "clips"
        create_fictional_clip(clips, fixture)
        original = clips / fixture["id"]
        legacy = original / "blindspots.md"
        legacy.write_text("# Blind Spots\n\nMy old annotation\n", encoding="utf-8")
        old_bytes = legacy.read_bytes()
        with wave.open(str(original / "audio.wav")) as src:
            segment = fixture["segments"][1]
            src.setpos(segment["original_start_ms"] * SAMPLE_RATE // 1000)
            frames = (segment["original_end_ms"] - segment["original_start_ms"]) * SAMPLE_RATE // 1000
            expected_audio = src.readframes(frames)

        with session(driver, clips) as page:
            by_id = page.get_by_test_id
            by_id("open-notes-btn").click()
            expect(by_id("notes-empty")).to_be_visible()
            page.keyboard.press("Escape")
            page.keyboard.press("Control+3")
            page.keyboard.press("Alt+ArrowRight")
            sentence = by_id("deep-segment-text")
            expect(sentence).to_have_text(SEG2_TEXT)
            expect(sentence.locator(".weak-inline", has_text="it").first).to_be_visible()
            select_text(sentence, phrase)
            expect(by_id("save-note-btn")).to_contain_text("保存选文")
            page.screenshot(path=SHOT_DIR / "select-expression.png")
            by_id("save-note-btn").click()
            expect(by_id("status-message")).to_contain_text("已保存到学习笔记")
            # Reject a different or unidentified library without reloading the
            # current lesson and losing an unsaved comment.
            by_id("note-options").click()
            draft = by_id("new-note-comment")
            draft.fill("unsaved draft")
            notes_url = page.url + "api/notes"
            current = page.request.get(notes_url).json()
            for data in ({"notes": current["notes"]}, {**current, "library_key": "other-library"}):
                page.route(notes_url, lambda route: route.fulfill(json=data), times=1)
                by_id("open-notes-btn").click()
                expect(by_id("notes-dialog").get_by_role("alert")).to_contain_text("读取学习笔记失败")
                expect(by_id("note-item")).to_have_count(0)
                by_id("close-notes-btn").click()
                expect(draft).to_have_value("unsaved draft")
            by_id("open-notes-btn").click()
            expect(by_id("note-item")).to_have_count(1)
            expect(by_id("note-selected-text")).to_have_text(phrase)
            expect(by_id("note-translation")).to_have_count(0)
            expect(by_id("note-status")).to_have_value("pending")
            note_id = by_id("note-item").get_attribute("data-note-id")
            note_url = f"{notes_url}/{note_id}"
            library = current["library_key"]
            # A textarea normalizes CRLF to LF. Opening this note must not mark it
            # dirty or submit that older text when another window edits it.
            by_id("close-notes-btn").click()
            expect(draft).to_have_value("unsaved draft")
            assert page.request.post(note_url, data={"library_key": library, "comment": "first\r\nsecond"}).ok
            by_id("open-notes-btn").click()
            expect(by_id("note-comment")).to_have_value("first\nsecond")
            expect(by_id("note-update-btn")).to_be_disabled()
            assert page.request.post(note_url, data={"library_key": library, "comment": comment}).ok
            by_id("note-status").select_option("reviewing")
            by_id("note-update-btn").click()
            expect(by_id("note-feedback")).to_contain_text("已保存更改")
            expect(by_id("note-comment")).to_have_value(comment)
            assert legacy.read_bytes() == old_bytes

            by_id("close-notes-btn").click()
            page.keyboard.press("Control+1")
            move = by_id("trash-" + fixture["id"])
            restore = by_id("restore-" + fixture["id"])
            move.press("Enter")
            expect(move).to_have_count(0)
            by_id("toggle-trash").click()
            restore.press("Enter")
            expect(move).to_be_visible()
            assert legacy.read_bytes() == old_bytes
            move.press("Enter")
            expect(restore).to_be_visible()
            by_id("empty-trash").click()
            page.screenshot(path=SHOT_DIR / "confirm-empty-trash.png")
            by_id("confirm-empty-trash").click()
            expect(by_id("trash-list")).to_contain_text("回收站为空")
            assert not original.exists()
            assert [p.read_bytes() for p in clips.rglob("blindspots.md")] == [old_bytes]

        with session(driver, clips) as page:
            by_id = page.get_by_test_id
            expect(by_id("clip-item-" + fixture["id"])).to_have_count(0)
            by_id("open-notes-btn").press("Enter")
            expect(by_id("note-selected-text")).to_have_text(phrase)
            expect(by_id("note-sentence")).to_have_text(SEG2_TEXT)
            expect(by_id("note-source")).to_contain_text(fixture["title"])
            expect(by_id("note-comment")).to_have_value(comment)
            expect(by_id("note-status")).to_have_value("reviewing")
            with page.expect_response("**/api/notes/*/audio.wav") as response:
                by_id("note-play-btn").click()
            assert response.value.ok
            with wave.open(io.BytesIO(response.value.body())) as audio:
                assert audio.getframerate() == SAMPLE_RATE and audio.getnchannels() == 1
                assert audio.readframes(audio.getnframes()) == expected_audio
            page.wait_for_function("""() => {
                const audio = document.querySelector('[data-testid="note-audio"]');
                return audio && !audio.paused && audio.currentTime > 0.1;
            }""", timeout=5000)
            page.screenshot(path=SHOT_DIR / "offline-playback.png")
            by_id("note-comment").fill("跟读完成")
            by_id("note-status").select_option("mastered")
            by_id("note-update-btn").click()
            expect(by_id("note-feedback")).to_contain_text("已保存更改")
            by_id("close-notes-btn").click()
            page.set_viewport_size({"width": 1024, "height": 700})
            by_id("locale-toggle").click()
            by_id("open-notes-btn").click()
            expect(by_id("note-status")).to_have_value("mastered")
            expect(by_id("note-comment")).to_have_value("跟读完成")
            expect(by_id("notes-dialog")).to_contain_text("Study Notes")
            by_id("note-delete-btn").click()
            by_id("note-cancel-delete-btn").click()
            expect(by_id("note-item")).to_have_count(1)
            by_id("note-delete-btn").click()
            by_id("note-confirm-delete-btn").click()
            expect(by_id("notes-empty")).to_be_visible()
            page.reload(wait_until="networkidle")
            by_id("open-notes-btn").click()
            expect(by_id("notes-empty")).to_be_visible()
        print(f"PASS restore, empty Trash, legacy records, offline restart, {frames} matching PCM frames, playback, comments, status, deletion")


if __name__ == "__main__":
    main()
