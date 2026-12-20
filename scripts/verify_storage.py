"""Check a real temporary library, then simulate desktop resources in the dialog."""
import tempfile
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

from verify_e2e import CLIP_FIXTURES, SHOT_DIR, create_fictional_clip
from verify_notes import session


def main():
    SHOT_DIR.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as driver:
        clips = Path(tmp) / "clips"
        fixture = CLIP_FIXTURES[0]
        create_fictional_clip(clips, fixture)
        with session(driver, clips) as page:
            by_id = page.get_by_test_id
            page.keyboard.press("Control+1")
            by_id("open-settings").click()
            expect(by_id("storage-learning")).to_contain_text("KiB")
            expect(by_id("storage-cache")).to_contain_text("桌面版")
            page.keyboard.press("Control+2")
            expect(page.locator("#settings-dialog")).to_be_visible()
            by_id("storage-trash").locator("button").click()
            expect(by_id("trash-list")).to_be_visible()
            by_id("trash-" + fixture["id"]).click()
            expect(by_id("restore-" + fixture["id"])).to_be_visible()
            by_id("open-settings").click()
            expect(by_id("storage-trash")).to_contain_text("KiB")
            page.keyboard.press("Escape")

            usage = dict(learning=20881213, model=147769510, cache=2039481, trash=340000)
            removed = []

            def storage(route):
                if route.request.method == "DELETE":
                    target = route.request.post_data_json
                    removed.append(target)
                    usage[target] = 0
                    route.fulfill(json={"cleaned": True})
                else:
                    route.fulfill(json=usage)

            page.route("**/api/storage", storage)
            by_id("open-settings").press("Enter")
            model = by_id("storage-model")
            expect(model).to_contain_text("MiB")
            page.screenshot(path=SHOT_DIR / "storage.png")
            model.locator("button").dblclick()
            assert not removed
            if model.get_by_text("取消").count() == 0:
                model.locator("button").click()
            expect(model).to_contain_text("148 MB")
            model.get_by_text("取消").click()
            assert not removed
            by_id("storage-cache").locator("button").click()
            expect(by_id("storage-cache").locator("button")).to_be_disabled()
            assert removed == ["cache"]
            model.locator("button").click()
            model.get_by_text("移除模型").click()
            expect(model.locator("button")).to_be_disabled()
            assert removed == ["cache", "model"]
    print("PASS storage, trash navigation, model confirmation and cache isolation")


if __name__ == "__main__":
    main()
