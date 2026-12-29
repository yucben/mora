"""Verify the inline corrections shown after grading Blind Dictation."""
import tempfile
from copy import deepcopy
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

from verify_e2e import CLIP_FIXTURES, SEG2_TEXT, create_fictional_clip
from verify_notes import session

LONG_SENTENCE = (
    "We rehearse the opening lines until the whole room settles down and the children "
    "who have been preparing for the event all week decide to take a walk near the "
    "river together before they return to the village in the morning."
)


def verify(page):
    item = page.get_by_test_id
    field = item("dictation-input")
    tokens = item("diff-output").locator(".diff-tok")

    def grade(answer):
        field.fill(answer)
        with page.expect_response("**/grade") as response:
            field.press("Enter")
        assert response.value.ok
        expect(item("diff-verdict")).to_be_visible()
        expect(field).to_be_focused()
        expect(field).to_have_value(answer)

    page.keyboard.press("Control+2")
    page.set_viewport_size({"width": 900, "height": 600})
    grade("Thanks meeting me at the harbor studio.")
    expect(item("diff-output").locator(".diff-issue-chip").first).to_be_in_viewport(ratio=1)
    expect(item("diff-verdict")).to_be_in_viewport(ratio=1)
    expect(field).to_be_in_viewport(ratio=1)

    page.locator("#reading-size").select_option("large")
    grade("Thanks meeting me at the harbor studio.")
    expect(item("diff-output").locator(".diff-issue-chip").first).to_be_in_viewport(ratio=1)
    expect(item("diff-output").locator(".diff-tokens")).to_be_in_viewport(ratio=1)
    expect(field).to_be_in_viewport(ratio=1)
    page.locator("#reading-size").select_option("default")

    grade("Thanks for really meeting me at the harbor studio.")
    expect(tokens.nth(2).locator(".diff-strike")).to_have_text("really")
    expect(tokens.nth(3)).to_have_text("meeting")

    item("next-seg-btn").click()
    grade(SEG2_TEXT.replace("There's", "There").replace(" simple ", " "))
    expect(tokens.nth(0)).to_have_text("There's")
    expect(tokens.nth(0)).to_have_attribute("data-tier", "orange")
    expect(tokens.nth(5)).to_have_text("+simple")

    # The extra word falls between the two parts of a single contraction.
    grade(SEG2_TEXT.replace("There's", "There really is"))
    expect(tokens.nth(0)).to_have_text("There really is → There's")
    expect(tokens.nth(0).locator(".diff-strike")).to_have_text("really")

    item("next-seg-btn").click()
    grade(LONG_SENTENCE.replace("until the", "until").replace("near the", "near").replace("in the", "in"))
    expect(tokens.nth(2)).to_have_text("the")
    expect(tokens.nth(6)).to_have_text("+the")
    expect(item("diff-output").locator(".diff-issue-chip")).to_have_count(3)
    expect(item("diff-output").locator(".diff-issue-chip").first).to_be_in_viewport(ratio=1)
    expect(item("diff-verdict")).to_be_in_viewport(ratio=1)
    expect(field).to_be_in_viewport(ratio=1)

    item("next-seg-btn").click()
    grade("She's gone, but I read it.")
    expect(item("diff-output")).to_contain_text("had 或 would")
    grade("She gone, but I read it.")
    expect(item("diff-output")).to_contain_text("is 或 has")
    item("locale-toggle").click()
    expect(item("diff-output")).to_contain_text("is or has")
    expect(item("diff-output")).to_contain_text("had or would")

    item("next-seg-btn").click()
    page.keyboard.press("Control+3")
    expect(item("deep-segment-text")).to_have_text("She’s been here and she’s ready.")
    readings = item("coach-weak-forms").locator(".weak-form-note")
    for expansion in ("she has", "she is"):
        expect(readings.filter(has_text=expansion)).to_have_count(1)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as driver:
        clips = Path(tmp) / "clips"
        clip = deepcopy(CLIP_FIXTURES[0])
        clip["segments"][2]["text"] = LONG_SENTENCE
        clip["segments"][3]["text"] = "She's gone, but I'd read it."
        clip["duration_ms"] = 16000
        clip["segments"].append(dict(id=5, text="She’s been here and she’s ready.",
                                     original_start_ms=13400, original_end_ms=15900))
        create_fictional_clip(clips, clip)
        with session(driver, clips) as page:
            verify(page)
