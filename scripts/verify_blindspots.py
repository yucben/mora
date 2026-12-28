"""A repeated Add must not silently replace a learner's blind spot annotation."""
import tempfile
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

from verify_e2e import CLIP_FIXTURES, create_fictional_clip
from verify_notes import session


def main():
    fixture = CLIP_FIXTURES[0]
    with tempfile.TemporaryDirectory() as directory, sync_playwright() as driver:
        clips = Path(directory) / "clips"
        create_fictional_clip(clips, fixture)
        with session(driver, clips) as page:
            item = page.get_by_test_id
            item("stage-tab-3").click()
            word = item("blindspot-phrase-input")
            note = item("blindspot-note-input")
            add = item("blindspot-submit-btn")
            spots = item("blindspot-list")
            word.fill("for")
            note.fill("Listen for the weak vowel.")
            add.click()
            expect(spots).to_contain_text("Listen for the weak vowel.")
            word.fill(" FOR ")
            add.click()
            expect(note).to_have_value("Listen for the weak vowel.")

            # Cancel keeps both the saved text and the proposed edit.
            note.fill("Link it to meeting.")
            page.once("dialog", lambda dialog: dialog.dismiss())
            add.click()
            expect(note).to_have_value("Link it to meeting.")
            expect(spots).to_contain_text("Listen for the weak vowel.")

            # Another page saves before this page confirms the old value.
            url = f"{page.url}api/clips/{fixture['id']}/blindspots"
            entry = dict(segment_id=1, kind="weak_form", phrase="for")
            latest = "The other page changed this."
            saved = page.request.post(url, data=dict(entry, note=latest, expected_note="Listen for the weak vowel."))
            assert saved.ok, saved.text()
            page.once("dialog", lambda dialog: dialog.accept())
            with page.expect_response(lambda r: r.url == url and r.request.method == "POST") as response:
                add.click()
            assert response.value.status == 409
            expect(spots).to_contain_text(latest)
            expect(note).to_have_value("Link it to meeting.")

            page.once("dialog", lambda dialog: dialog.accept())
            add.click()
            expect(spots).to_contain_text("Link it to meeting.")
            assert page.request.post(url, data=dict(entry, note="")).ok
            assert page.request.post(url, data=dict(entry, note="unconfirmed")).status == 409

        with session(driver, clips) as page:
            page.get_by_test_id("stage-tab-3").click()
            spots = page.get_by_test_id("blindspot-list")
            expect(spots).to_contain_text("Link it to meeting.")
            expect(spots.get_by_role("button")).to_have_count(1)


if __name__ == "__main__":
    main()
