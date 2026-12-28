"""Check the dictionary and neighboring speech against the real host and a loopback coach."""
import io
import tempfile
import wave
from http.server import ThreadingHTTPServer
from pathlib import Path
from threading import Thread

from playwright.sync_api import expect, sync_playwright

from verify_coach import Gateway, LESSON, TOKEN
from verify_dictionary import click_word
from verify_e2e import CLIP_FIXTURES, SAMPLE_RATE, create_fictional_clip
from verify_notes import select_text, session


def verify(driver, clips, gateway):
    # Both neighbors read "late." but belong to different recordings. The
    # preceding one ends a split sentence, with translation on its first part.
    fixture = {
        **CLIP_FIXTURES[0],
        "segments": [
            {"id": 90, "text": "I was running", "original_start_ms": 0, "original_end_ms": 1000,
             "translation": "我快迟到了。请稍等。"},
            {"id": 2, "text": "late.", "original_start_ms": 1100, "original_end_ms": 1800},
            {"id": 73, "text": "We were", "original_start_ms": 1900, "original_end_ms": 2800},
            {"id": 6, "text": "running late.", "original_start_ms": 3000, "original_end_ms": 4000},
            {"id": 34, "text": "late.", "original_start_ms": 4300, "original_end_ms": 5100},
        ],
        "words": [
            {"text": "late.", "start_ms": 1150, "end_ms": 1650},
            {"text": "late.", "start_ms": 4500, "end_ms": 5000},
        ],
    }
    create_fictional_clip(clips, fixture)
    with session(driver, clips) as page:
        by_id = page.get_by_test_id
        assert page.request.put(page.url + "api/coach", data={
            "enabled": True, "model": "fiction", "language": "zh", "api_key": TOKEN,
            "endpoint": f"http://127.0.0.1:{gateway.server_port}/v1",
        }).ok
        page.keyboard.press("Control+2")
        page.keyboard.press("Alt+ArrowRight")
        page.keyboard.press("Alt+ArrowRight")
        by_id("dictation-input").fill("PRIVATE_DRAFT")
        page.keyboard.press("Control+3")
        block = by_id("deep-segment-text")
        expect(block).to_have_text("We were running late.")
        expect(page.locator(".note-translation")).to_have_text(LESSON["translation"])

        click_word(page, block, "running")
        by_id("word-details").click()
        by_id("word-question").click()
        field = by_id("question-input")
        expect(field).to_be_focused()
        expect(by_id("question-selection")).to_contain_text("running")
        assert not any("question" in call for call in gateway.calls)
        field.fill("What does it mean?")
        field.press("Enter")
        expect(by_id("question-answer")).to_have_count(1)
        questions = [call for call in gateway.calls if "question" in call]
        assert questions[0]["selection"] == dict(sentence="We were running late.", text="running",
                                                   start=8, end=15, example=False)
        for side, segment_id, start in [("next", 34, 4500), ("prev", 2, 1150)]:
            select_text(by_id("deep-context-" + side), "late")
            with page.expect_response(f"**/segments/{segment_id}/passage.wav?*") as audio:
                by_id("play-selection").click()
            assert audio.value.ok and f"start_ms={start}&end_ms={start+500}" in audio.value.url

        by_id("ask-grammar").click()
        expect(by_id("question-answer")).to_have_count(2)
        question = [call for call in gateway.calls if "question" in call][-1]
        assert question["sentence"] == "I was running late." and not question["history"]
        assert question["selection"] == dict(sentence=question["sentence"], text="late",
                                               start=14, end=18, example=False)
        by_id("note-options").click()
        by_id("include-answer").last.check()
        by_id("locale-toggle").click()
        expect(by_id("include-answer").last).to_be_checked()
        with page.expect_response("**/segments/2/notes") as saved:
            by_id("save-note-btn").click()
        note = saved.value.json()
        assert not note["example"] and note["segment_id"] == 2 and note["selected_text"] == "late"
        assert note["sentence"] == question["sentence"]
        assert note["translation"] == fixture["segments"][0]["translation"]
        assert len(note["answers"]) == 1 and note["answers"][0]["question"] == question["question"]
        assert note["answers"][0]["selection"] == dict(text="late", segment_id=2, example=False)
        wav = page.request.get(page.url + "api/notes/" + note["id"] + "/audio.wav")
        with wave.open(io.BytesIO(wav.body())) as excerpt, \
                wave.open(str(clips / fixture["id"] / "audio.wav")) as original:
            frames = 1800 * SAMPLE_RATE // 1000
            assert excerpt.getnframes() == frames
            assert excerpt.readframes(frames) == original.readframes(frames)
        # A word question can start before the learner has enabled coaching.
        by_id("coach-settings").click()
        by_id("coach-enabled").uncheck()
        by_id("coach-save").click()
        expect(field).to_be_hidden()
        expect(block).to_be_visible()
        click_word(page, block, "running")
        by_id("word-question").click()
        by_id("coach-key").fill(TOKEN)
        by_id("coach-enabled").check()
        by_id("coach-save").click()
        expect(field).to_be_focused()
        expect(by_id("question-selection")).to_contain_text("running")
        by_id("ask-grammar").click()
        expect(by_id("question-answer")).to_have_count(1)
        follow_up = [call for call in gateway.calls if "question" in call][-1]
        assert follow_up["selection"] == questions[0]["selection"] and not follow_up["history"]

        # An unchanged Save must be as harmless as closing the settings.
        by_id("note-options").click()
        by_id("include-answer").check()
        draft = "Can you explain that another way?"
        field.fill(draft)
        field.press("Control+s")
        by_id("coach-settings").click()
        by_id("coach-save").click()
        expect(by_id("coach-save")).to_be_hidden()
        expect(field).to_have_value(draft)
        expect(by_id("include-answer")).to_be_checked()
        expect(by_id("question-selection")).to_contain_text("running")
        assert len(page.request.get(page.url + "api/notes").json()["notes"]) == 1
        field.press("Enter")
        expect(by_id("question-answer")).to_have_count(2)
        turns = [c for c in gateway.calls if "question" in c]
        assert turns[-1]["history"] == [
            dict(question=follow_up["question"], answer=by_id("question-answer").first.inner_text())
        ]

        # Two identical prompts need separate targets even after saving the whole sentence.
        select_text(block, "late")
        by_id("ask-grammar").click()
        expect(by_id("question-answer")).to_have_count(3)
        by_id("question-selection").click()
        by_id("include-answer").last.check()
        with page.expect_response("**/segments/73/notes") as saved:
            by_id("save-note-btn").click()
        whole = saved.value.json()
        assert whole["selected_text"] == whole["sentence"] == "We were running late."
        assert [reply["question"] for reply in whole["answers"]] == [follow_up["question"]] * 2
        assert [reply["selection"] for reply in whole["answers"]] == [
            dict(text=word, segment_id=73, example=False) for word in ("running", "late")
        ]

    with session(driver, clips) as page:
        page.get_by_test_id("open-notes-btn").click()
        saved = page.locator(f'[data-note-id="{whole["id"]}"]')
        expect(saved.get_by_test_id("note-answer").locator("strong")).to_have_text([
            f'“{word}” · {follow_up["question"]}' for word in ("running", "late")
        ])
        print("PASS dictionary, settings, scoped history, offline answer labels, repeated neighbors and audio")


def main():
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as driver, \
            ThreadingHTTPServer(("127.0.0.1", 0), Gateway) as server:
        server.calls = []
        server.echo = False
        Thread(target=server.serve_forever, daemon=True).start()
        try:
            verify(driver, Path(tmp) / "clips", server)
        finally:
            server.shutdown()


if __name__ == "__main__":
    main()
