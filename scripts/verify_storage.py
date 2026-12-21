"""Check a real temporary library, then simulate desktop resources in the dialog."""
import tempfile
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

from verify_e2e import CLIP_FIXTURES, SHOT_DIR, create_fictional_clip
from verify_notes import session


def seed_web_cache(clips):
    scratch = clips / ".mora-worker-v1"
    key = "ab" * 32
    fragments = scratch / f"resume-{key}" / "fragments.bin"
    fragments.parent.mkdir(parents=True)
    (scratch / ".owner").write_bytes(b"com.yucben.mora worker scratch v1\n")
    fragments.write_bytes(b"Mora HLS v1\n" + bytes.fromhex(key) + bytes(1024 * 1024))
    # A web host can share the library with other workers and the desktop app.
    keep = [
        fragments.with_name("keep.txt"),
        scratch / "ingest-other" / "in-progress",
        clips.parent / "models" / "base.en" / "model.bin",
        clips.parent / "models" / "base.en" / "model.bin.part-abcdefgh",
    ]
    for file in keep:
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_bytes(b"untouched")
    return fragments, keep


def main():
    SHOT_DIR.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as driver:
        clips = Path(tmp) / "clips"
        fixture = CLIP_FIXTURES[0]
        create_fictional_clip(clips, fixture)
        fragments, keep = seed_web_cache(clips)
        with session(driver, clips) as page:
            by_id = page.get_by_test_id
            page.keyboard.press("Control+1")
            with page.expect_response("**/api/storage") as initial:
                by_id("open-settings").click()
            usage = initial.value.json()
            assert usage["cache"] == fragments.stat().st_size, usage
            assert usage["model"] is None
            expect(by_id("storage-learning")).to_contain_text("KiB")
            expect(by_id("storage-model")).to_contain_text("桌面版")
            cache = by_id("storage-cache")
            expect(cache).to_contain_text("1.00 MiB")
            with page.expect_response(lambda r: r.url.endswith("/api/storage") and r.request.method == "GET") as refresh:
                cache.locator("button").click()
            assert refresh.value.json() == {**usage, "cache": 0}
            expect(cache).to_contain_text("0 B")
            expect(cache.locator("button")).to_be_disabled()
            assert not fragments.exists()
            for file in keep:
                assert file.read_bytes() == b"untouched", file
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
            for x, y in ((10, 16), (46, 16), (11, 30)):
                model.locator("button").dblclick(position={"x": x, "y": y})
                expect(model).to_contain_text("148 MB")
                model.get_by_text("取消").click()
                assert not removed
            by_id("storage-cache").locator("button").click()
            expect(by_id("storage-cache").locator("button")).to_be_disabled()
            assert removed == ["cache"]
            model.locator("button").click()
            model.locator(".btn-danger-active").click()
            expect(model.locator("button")).to_be_disabled()
            assert removed == ["cache", "model"]
    print("PASS storage, trash navigation, model confirmation and cache isolation")


if __name__ == "__main__":
    main()
