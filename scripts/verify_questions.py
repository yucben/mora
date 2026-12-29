"""Exercise question and translation controls with a synthetic, local-only coach."""
import tempfile
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

from verify_dictionary import click_word
from verify_e2e import CLIP_FIXTURES, SHOT_DIR, create_fictional_clip
from verify_notes import select_text, session

EXAMPLE = "I meant to call you."
TRANSLATION = "谢谢你来工作室见我。"
ANSWER = "Here, mean to expresses intent."


def main():
    SHOT_DIR.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as driver:
        clips = Path(tmp) / "clips"
        create_fictional_clip(clips, CLIP_FIXTURES[0])
        with session(driver, clips) as page:
            by_id = page.get_by_test_id
            calls, generated, replies = [], [], []
            enabled = True

            def coach(route):
                url = route.request.url
                calls.append(url)
                if route.request.method == "POST":
                    assert route.request.post_data_json == {}
                    generated.append(url)
                lesson = route.fetch(method="GET").json()
                ready = "/segments/2/" not in url or url in generated
                lesson.update(
                    lesson_key=url.split("/")[-2], coach_enabled=enabled,
                    language="zh", ai_ready=ready, examples=[EXAMPLE],
                    explanations=["Meaning", "Culture", "Structure", "Try another example.", "Stress"],
                    translation=TRANSLATION if ready else None,
                )
                route.fulfill(json=lesson)

            def ask(route):
                payload = route.request.post_data_json
                replies.append(payload)
                if payload["question"] == "retry":
                    route.fulfill(status=502)
                else:
                    route.fulfill(json={"answer": ANSWER})

            page.route("**/segments/*/coach", coach)
            page.route("**/segments/*/ask", ask)
            page.keyboard.press("Control+2")
            toggle = by_id("translation-toggle")
            output = by_id("practice-translation")
            by_id("dictation-input").fill("private draft")
            expect(output).to_be_empty()
            assert not calls
            toggle.click()
            expect(output).to_have_text(TRANSLATION)
            assert not generated
            page.keyboard.press("Alt+ArrowRight")
            expect(output).to_be_empty()
            enabled = False
            toggle.click()
            expect(output).to_contain_text("还没有译文")
            toggle.click()
            assert not generated
            enabled = True
            delayed = []
            page.route("**/segments/2/coach", delayed.append, times=1)
            with page.expect_request("**/segments/2/coach"):
                toggle.click()
            page.keyboard.press("Alt+ArrowRight")
            with page.expect_response("**/segments/2/coach"):
                delayed[0].fulfill(json=dict(coach_enabled=True, ai_ready=False))
            expect(output).to_be_empty()
            assert not generated
            page.keyboard.press("Alt+ArrowLeft")
            toggle.click()
            expect(output).to_have_text(TRANSLATION)
            assert len(generated) == 1
            page.keyboard.press("Control+4")
            expect(output).to_be_empty()
            toggle.click()
            expect(output).to_have_text(TRANSLATION)
            page.evaluate("window.dispatchEvent(new Event('blur'))")
            expect(output).to_be_empty()
            toggle.click()
            expect(output).to_have_text(TRANSLATION)
            expect(output).to_be_empty(timeout=11500)
            toggle.click()
            expect(output).to_have_text(TRANSLATION)
            page.reload(wait_until="networkidle")
            expect(output).to_be_empty()
            page.keyboard.press("Alt+ArrowLeft")
            page.keyboard.press("Control+3")
            field = by_id("question-input")
            expect(field).to_be_visible()
            by_id("note-options").click()
            by_id("new-note-comment").fill("private note")
            by_id("coach-section-3").locator("summary").click()
            select_text(page.locator("[data-study-example]").first, "meant to")
            expect(by_id("question-selection")).to_contain_text("meant to")
            expect(by_id("play-selection")).to_be_hidden()
            assert not replies
            by_id("ask-translate").click()
            expect(by_id("question-answer")).to_have_text(ANSWER)
            span = dict(text="meant to", sentence=EXAMPLE, start=2, end=10, example=True)
            assert replies[0] == dict(lesson_key="1", question="结合上下文翻译这里的英文。", selection=span, history=[])
            field.click()
            field.fill("Can you simplify this example?")
            by_id("locale-toggle").click()
            expect(by_id("question-selection")).to_contain_text("meant to")
            expect(field).to_have_value("Can you simplify this example?")
            by_id("locale-toggle").click()
            field.press("Enter")
            expect(by_id("question-answer")).to_have_count(2)
            assert replies[1] == dict(lesson_key="1", question="Can you simplify this example?", selection=span,
                                      history=[dict(question=replies[0]["question"], answer=ANSWER)])
            assert not page.request.get(page.url + "api/notes").json().get("notes")
            by_id("include-answer").last.check()
            by_id("locale-toggle").click()
            expect(by_id("include-answer").last).to_be_checked()
            expect(by_id("question-selection")).to_contain_text("meant to")
            page.locator(".lesson-questions").evaluate("panel => panel.scrollIntoView({block: 'center'})")
            assert by_id("ask-submit").evaluate("el => el.clientHeight < 50")
            page.screenshot(path=SHOT_DIR / "questions.png")
            with page.expect_response("**/segments/1/notes") as saved:
                by_id("save-note-btn").click()
            note = saved.value.json()
            assert note["example"] and note["sentence"] == EXAMPLE
            assert note["selected_text"] == "meant to"
            assert note["answers"] == [dict(question=replies[1]["question"], answer=ANSWER,
                                            selection=dict(text="meant to", segment_id=1, example=True))]
            assert note["comment"] == "private note"
            by_id("locale-toggle").click()
            select_text(by_id("question-answer").last, "expresses intent")
            field.click()
            by_id("locale-toggle").click()
            expect(by_id("question-selection")).to_contain_text("expresses intent")
            by_id("locale-toggle").click()
            by_id("ask-grammar").click()
            expect(by_id("question-answer")).to_have_count(3)
            assert replies[2]["selection"]["sentence"] == ANSWER
            assert not replies[2]["history"]
            by_id("question-selection").click()
            field.fill("retry")
            by_id("ask-submit").click()
            expect(page.locator(".lesson-questions [role=status]")).to_contain_text("请重试")
            expect(field).to_have_value("retry")
            assert "selection" not in replies[3]
            page.keyboard.press("Alt+ArrowRight")
            expect(by_id("question-answer")).to_have_count(0)
            expect(field).to_have_value("")
            select_text(by_id("deep-segment-text"), "keep it together")
            by_id("ask-sound").click()
            expect(by_id("question-answer")).to_have_count(1)
            assert not replies[-1]["selection"]["example"] and not replies[-1]["history"]
            by_id("question-selection").click()
            block = by_id("deep-segment-text")
            block.scroll_into_view_if_needed()
            click_word(page, block, "keep")
            expect(by_id("word-question")).to_be_visible()
            expect(by_id("word-details")).to_have_count(0)
            by_id("word-question").click()
            expect(field).to_be_focused()
            expect(by_id("question-selection")).to_contain_text("keep")
            assert len(replies) == 5
            pending = []
            page.route("**/segments/2/ask", pending.append, times=1)
            with page.expect_request("**/segments/2/ask"):
                by_id("ask-grammar").click()
            page.keyboard.press("Alt+ArrowRight")
            expect(by_id("question-answer")).to_have_count(0)
            with page.expect_response("**/segments/2/ask"):
                pending[0].fulfill(json={"answer": "old answer"})
            expect(field).to_be_visible()
            expect(by_id("question-answer")).to_have_count(0)
            expect(by_id("include-answer")).to_have_count(0)
            assert "private" not in str(replies)
        print("PASS practice translations, example context, multi-turn questions, scoped history, retry and chosen note")


if __name__ == "__main__":
    main()
