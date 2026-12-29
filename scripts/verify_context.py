"""Use a split sentence and a distant transcript island, entirely offline."""
import io
import tempfile
import wave
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

from verify_e2e import CLIP_FIXTURES, SAMPLE_RATE, SHOT_DIR, create_fictional_clip
from verify_notes import select_text, session


def main():
    sentence = "I was running late for another meeting."
    phrase = "running late"
    example = "We were running late."
    comment = "下次开会前跟读。"
    translation = "我去参加另一场会，快迟到了。"
    clip = {
        **CLIP_FIXTURES[0],
        "duration_ms": 14800,
        "segments": [
            {"id": 76, "text": "I was running", "original_start_ms": 200, "original_end_ms": 1400},
            {"id": 2, "text": "late for another meeting.", "original_start_ms": 1500,
             "original_end_ms": 3500, "translation": translation},
            {"id": 44, "text": "go home go now.", "original_start_ms": 13000, "original_end_ms": 14600},
        ],
        "words": [
            {"text": word, "start_ms": start, "end_ms": end}
            for word, start, end in zip(sentence.split(), [200, 400, 900, 1500, 2000, 2300, 2900],
                                         [400, 900, 1400, 2000, 2300, 2900, 3500])
        ] + [
            {"text": "go", "start_ms": 13000, "end_ms": 13300},
            {"text": "now.", "start_ms": 14300, "end_ms": 14600},
        ],
    }
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as driver:
        clips = Path(tmp) / "clips"
        create_fictional_clip(clips, clip)
        source = clips / clip["id"]
        with wave.open(str(source / "audio.wav")) as wav:
            wav.setpos(SAMPLE_RATE // 5)
            expected = wav.readframes(33 * SAMPLE_RATE // 10)

        with session(driver, clips) as page:
            def sample_answers(route):
                # Keep the real offline analysis. Supply only the optional coach content.
                lesson = route.fetch().json()
                assert lesson["context"]["sentence"] == lesson["text"] == sentence
                assert lesson["context"]["next"] is None
                lesson.update(examples=[example], answers=[
                    {"question": "Why running?", "answer": "这里说的是时间。"},
                    {"question": "Another example?", "answer": "Leave this out."},
                ])
                route.fulfill(json=lesson)

            page.route("**/segments/76/coach", sample_answers)
            by_id = page.get_by_test_id
            page.keyboard.press("Control+3")
            active = by_id("deep-segment-text")
            expect(active).to_have_text(sentence)
            expect(by_id("coach-notes")).to_contain_text(phrase)
            expect(by_id("deep-context-next")).not_to_contain_text("go home")
            with page.expect_response("**/passage.wav?*") as response:
                by_id("play-sentence").click()
            with wave.open(io.BytesIO(response.value.body())) as wav:
                assert wav.getnframes() == len(expected) // 2
            select_text(active, phrase)
            with page.expect_response("**/passage.wav?*") as response:
                by_id("play-selection").click()
            assert "start_ms=900&end_ms=2000" in response.value.url
            with wave.open(io.BytesIO(response.value.body())) as wav:
                assert wav.getnframes() == 11 * SAMPLE_RATE // 10
            by_id("note-options").click()
            by_id("include-explanation").first.check()
            by_id("include-answer").first.check()
            by_id("new-note-comment").fill(comment)
            expect(by_id("save-note-btn")).to_contain_text("保存选文")
            # Redrawing the same lesson must preserve the pinned selection,
            # the translation opt-out, and the chosen explanation and answer.
            by_id("include-translation").uncheck()
            by_id("locale-toggle").click()
            expect(by_id("save-note-btn")).to_have_text("Save selection")
            expect(by_id("play-selection")).to_be_visible()
            expect(by_id("new-note-comment")).to_have_value(comment)
            expect(by_id("include-translation")).not_to_be_checked()
            expect(by_id("include-explanation").first).to_be_checked()
            expect(by_id("include-answer").first).to_be_checked()
            expect(by_id("include-answer").last).not_to_be_checked()
            pending = []
            page.route("**/segments/76/notes", pending.append, times=1)
            with page.expect_request("**/segments/76/notes"):
                by_id("save-note-btn").click()
            by_id("locale-toggle").click()
            expect(by_id("save-note-btn")).to_be_disabled()
            with page.expect_response("**/segments/76/notes") as saved:
                pending.pop().continue_()
            expect(by_id("save-note-btn")).to_be_enabled()
            expect(by_id("new-note-comment")).to_have_value("")
            switched = saved.value.json()
            assert switched["selected_text"] == phrase and switched["comment"] == comment
            assert switched["translation"] is None
            assert len(switched["explanations"]) == len(switched["answers"]) == 1
            assert phrase in switched["explanations"][0]
            assert switched["answers"][0]["question"] == "Why running?"
            library = page.request.get(page.url + "api/notes").json()["library_key"]
            assert page.request.delete(f"{page.url}api/notes/{switched['id']}", data={"library_key": library}).ok
            select_text(active, phrase)
            by_id("note-options").click()
            by_id("include-explanation").first.check()
            by_id("include-answer").first.check()
            by_id("new-note-comment").fill(comment)
            page.screenshot(path=SHOT_DIR / "context-selection.png")
            with page.expect_response("**/segments/76/notes") as saved:
                by_id("save-note-btn").click()
            note = saved.value.json()
            assert note["selected_text"] == phrase and note["sentence"] == sentence
            assert note["comment"] == comment and note["translation"] == translation
            assert len(note["answers"]) == len(note["explanations"]) == 1
            assert phrase in note["explanations"][0]
            select_text(page.locator("[data-study-example]").first, phrase)
            expect(by_id("play-selection")).to_be_hidden()
            with page.expect_response("**/segments/76/notes") as saved:
                page.keyboard.press("Control+s")
            sample = saved.value.json()
            assert sample["example"] and sample["sentence"] == example
            assert not sample["translation"] and not sample["comment"]
            # The next segment shares this same sentence, but owns a new draft.
            select_text(active, phrase)
            by_id("note-options").click()
            by_id("include-translation").uncheck()
            by_id("include-explanation").first.check()
            by_id("new-note-comment").fill(comment)
            page.keyboard.press("Alt+ArrowRight")
            expect(active).to_have_text(sentence)
            expect(by_id("save-note-btn")).to_have_text("保存整句")
            by_id("note-options").click()
            expect(by_id("new-note-comment")).to_have_value("")
            expect(by_id("include-translation")).to_be_checked()
            expect(by_id("include-explanation").first).not_to_be_checked()
            by_id("include-translation").uncheck()
            with page.expect_response("**/segments/2/notes") as saved:
                by_id("save-note-btn").click()
            plain = saved.value.json()
            assert plain["selected_text"] == sentence and not plain["translation"]
            assert not plain["explanations"] and not plain["answers"]
            assert page.request.delete(f"{page.url}api/notes/{plain['id']}", data={"library_key": library}).ok
            page.keyboard.press("Alt+ArrowRight")
            expect(active).to_have_text("go home go now.")
            expect(by_id("deep-context-prev")).not_to_contain_text("meeting")
            select_text(active, "now")
            expect(by_id("play-selection")).to_be_visible()
            select_text(active, "go now")
            expect(by_id("play-selection")).to_be_hidden()
            page.keyboard.press("Control+1")
            by_id("trash-" + clip["id"]).press("Enter")
            expect(by_id("trash-" + clip["id"])).to_have_count(0)
            by_id("toggle-trash").click()
            by_id("empty-trash").click()
            by_id("confirm-empty-trash").click()
            expect(by_id("trash-list")).to_contain_text("回收站为空")
            assert not source.exists()

        with session(driver, clips) as page:
            by_id = page.get_by_test_id
            by_id("open-notes-btn").click()
            expect(by_id("note-item")).to_have_count(2)
            expect(by_id("note-item").first).to_contain_text(example)
            expect(by_id("note-play-btn")).to_have_count(1)
            expect(by_id("note-translation")).to_have_text(translation)
            expect(by_id("note-comment").last).to_have_value(comment)
            expect(by_id("note-answer")).to_contain_text("这里说的是时间。")
            expect(by_id("note-answer").locator("strong")).to_have_text("Why running?")
            expect(by_id("note-explanation")).to_contain_text(phrase)
            expect(by_id("notes-dialog")).not_to_contain_text("Leave this out.")
            with page.expect_response("**/api/notes/*/audio.wav") as response:
                by_id("note-play-btn").click()
            with wave.open(io.BytesIO(response.value.body())) as wav:
                assert wav.readframes(wav.getnframes()) == expected
            page.wait_for_function('document.querySelector("[data-testid=note-audio]").currentTime > 0.1')
            page.screenshot(path=SHOT_DIR / "context-offline.png")
        print("PASS split sentence, timed selection, transcript gap, chosen answers, example, offline replay")


if __name__ == "__main__":
    main()
