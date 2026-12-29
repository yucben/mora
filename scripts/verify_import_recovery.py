"""Check offline import recovery against the release host and worker protocol.

Run with uv run --with playwright --with numpy python3 scripts/verify_import_recovery.py.
"""
from contextlib import contextmanager
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from playwright.sync_api import expect, sync_playwright

from verify_e2e import (
    CHROME_BIN, CLIP_FIXTURES, HOST_BIN, UI_DIR, create_fictional_clip, free_port, wait_health,
)

VIDEO = "studio00001"
LINK = f"https://youtu.be/{VIDEO}"
CLIP = "yt-full-" + VIDEO.encode().hex()

# Exercise the real validation, error protocol, segmentation and atomic publication.
# Only the network, media converter and speech model are replaced.
WORKER = r'''
from pathlib import Path
from urllib.parse import parse_qs, urlsplit
import time, wave
import ingest_worker as iw

root = Path(__file__).parent
def gate(name):
    deadline = time.monotonic() + 30
    while (root / name).exists():
        if time.monotonic() >= deadline:
            raise RuntimeError("test gate timed out")
        time.sleep(.02)

def lookup(url):
    gate("probe")
    parsed = urlsplit(url)
    video = parse_qs(parsed.query).get("v", [parsed.path.split("/")[-1]])[0]
    return dict(id=video, title=video, channel="Studio", is_live=video == "live0000001",
                duration=8 if video == "short000001" else 15,
                formats=[dict(format_id="140", acodec="aac", vcodec="none")])

def download(url, fmt, tmp, keep):
    with (root / "downloads").open("a") as log:
        print(url, file=log)
    gate("download")
    if (root / "fail").exists():
        raise iw.MediaError("connection reset")
    media = tmp / "media"
    media.touch()
    return media

def convert(ffmpeg, media, wav, offset, trim):
    with wave.open(str(wav), "wb") as out:
        out.setparams((1, 2, 16000, 0, "NONE", ""))
        out.writeframes(bytes(15 * 32000))

iw._extract_youtube_info = lookup
iw._cached_thumbnail = lambda _: None
iw._download_source = download
iw.resolve_ffmpeg_exe = lambda: "ffmpeg"
iw._run_ffmpeg_to_wav = convert
iw.packaged_model_requested = lambda *args: False
iw.resolve_whisper_model = lambda *args: "stub"
iw.transcribe_wav_local = lambda *args: [iw.WordTok(word, 1+i*.4, 1.35+i*.4)
    for i, word in enumerate("The studio is open for an interview today.".split())]
sys.exit(iw.main())
'''


@contextmanager
def session(browser, existing=False):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        clips = root / "clips"
        clips.mkdir()
        if existing:
            create_fictional_clip(clips, CLIP_FIXTURES[0])
        worker = root / "worker"
        worker.write_text(f"#!{sys.executable}\nimport sys\nsys.path.insert(0, {str(Path(__file__).parent.resolve())!r})\n" + WORKER)
        worker.chmod(0o700)
        port = str(free_port())
        origin = f"http://127.0.0.1:{port}"
        context = browser.new_context()
        context.route("**/*", lambda r: r.continue_() if r.request.url.startswith(origin + "/") else r.abort())
        page = context.new_page()
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        process = None

        def restart():
            nonlocal process
            if process:
                process.terminate()
                process.wait(timeout=6)
            process = subprocess.Popen([
                HOST_BIN, "--host", "127.0.0.1", "--port", port,
                "--data-dir", clips, "--ui-dir", UI_DIR, "--worker-cmd", worker,
            ])
            wait_health(origin)

        try:
            restart()
            page.goto(origin)
            page.get_by_test_id("toggle-import-btn").click()
            yield page, root, restart
            assert not errors, errors
        finally:
            context.close()
            if process:
                process.terminate()
                process.wait(timeout=6)


def probe(page, url=LINK):
    page.get_by_test_id("yt-url-input").fill(url)
    page.keyboard.press("Enter")


def prepare(page):
    el = page.get_by_test_id
    probe(page)
    el("yt-title-input").fill("My interview")
    el("yt-kind-select").select_option("interview")
    el("yt-keep-video").check()


def save(page):
    prepare(page)
    with page.expect_response("**/api/import/clip") as result:
        page.get_by_test_id("yt-import-submit-btn").click()
    assert result.value.ok, result.value.text()
    return result.value.json()["job_id"]


def expect_saved(page, root, downloads=1):
    el = page.get_by_test_id
    expect(el("clip-item-" + CLIP)).to_be_visible(timeout=10000)
    expect(el("start-blind-btn")).to_be_enabled()
    expect(el("yt-import-error")).to_have_count(0)
    expect(el("yt-import-progress")).to_have_count(0)
    assert len((root / "downloads").read_text().splitlines()) == downloads


def check_keyboard_and_codes(browser):
    with session(browser, existing=True) as (page, root, _):
        el = page.get_by_test_id
        pending = []
        page.route("**/api/import/probe", pending.append, times=1)
        with page.expect_request("**/api/import/probe"):
            probe(page)
        el("slice-title-input").fill("Topic 1")
        el("slice-start-select").select_option("2")
        el("slice-start-select").focus()
        pending.pop().fulfill(status=502, json={"error_code": "network"})
        expect(el("yt-import-error")).to_be_visible()
        expect(el("slice-start-select")).to_be_focused()
        page.keyboard.press("ArrowDown")
        expect(el("slice-title-input")).to_have_value("Topic 1")

        for url, code, zh, en in [
            ("https://youtu.be/short000001", "too_short", "10 秒", "10 seconds"),
            ("https://youtu.be/live0000001", "live", "直播", "live"),
            ("https://youtube.com/playlist?list=demo", "single_video", "单个视频", "single video"),
        ]:
            with page.expect_response("**/api/import/probe") as result:
                probe(page, url)
            assert result.value.json()["error_code"] == code, result.value.text()
            expect(el("yt-import-error")).to_contain_text(zh)
            el("locale-toggle").click()
            expect(el("yt-import-error")).to_contain_text(en)
            el("locale-toggle").click()

        (root / "probe").touch()
        probe(page)
        expect(el("yt-probe-btn")).to_be_disabled()
        page.keyboard.press("Enter")
        expect(el("yt-url-input")).to_be_visible()
        (root / "probe").unlink()
        expect(el("yt-import-submit-btn")).to_be_focused()
        page.keyboard.press("Escape")
        expect(page.locator("#topbar-clip-title")).to_have_text(CLIP_FIXTURES[0]["title"])
        el("toggle-import-btn").click()
        el("yt-url-input").fill("https://youtu.be/studio00002")
        expect(el("yt-import-submit-btn")).to_have_count(0)
        probe(page, "https://www.youtube.com/watch?v=studio0000%31")
        expect(el("yt-import-submit-btn")).to_be_focused()
        page.keyboard.press("Enter")
        expect_saved(page, root)
        expect(page.locator("#topbar-clip-title")).to_have_text(VIDEO)


def check_reload(browser):
    with session(browser) as (page, root, _):
        submissions = []
        page.context.on("request", lambda r: submissions.append(r) if r.url.endswith("/api/import/clip") else None)
        other = page.context.new_page()
        other.goto(page.url)
        other.get_by_test_id("toggle-import-btn").click()
        prepare(other)
        (root / "download").touch()
        job_id = save(page)
        expect(page.locator("#yt-import-pct-label")).to_have_text("15%")
        other.get_by_test_id("yt-import-submit-btn").click()
        page.reload()
        for tab in (page, other):
            expect(tab.locator("#yt-import-pct-label")).to_have_text("15%")
            expect(tab.get_by_test_id("yt-title-input")).to_have_value("My interview")
        assert len(submissions) == 1
        # Replaying one delivery is idempotent. An operation cannot be
        # reassigned to another library, source or set of import settings.
        endpoint = submissions[0].url
        body = submissions[0].post_data_json
        assert body["operation_id"] == job_id
        assert page.request.post(endpoint, data=body).json()["job_id"] == job_id
        for change in [
            {"library_key": "another-library"}, {"title": "Other"},
            {"kind": "news"}, {"keep_video": False},
            {"url": "https://youtu.be/studio00002", "video_id": "studio00002"},
        ]:
            assert page.request.post(endpoint, data={**body, **change}).status == 409, change
        (root / "download").unlink()
        for tab in (page, other):
            expect_saved(tab, root)
        assert len(submissions) == 1


def check_late_confirmation(browser):
    with session(browser) as (page, root, _):
        # Keep the first 202 in flight while a second tab finishes the job.
        (root / "download").touch()
        prepare(page)
        held = []
        page.route("**/api/import/clip", held.append, times=1)
        with page.expect_request("**/api/import/clip"):
            page.get_by_test_id("yt-import-submit-btn").click()
        route = held.pop()
        response = route.fetch()
        assert response.status == 202
        other = page.context.new_page()
        other.goto(page.url)
        expect(other.locator("#yt-import-pct-label")).to_have_text("15%")
        (root / "download").unlink()
        expect_saved(other, root)

        (root / "download").touch()
        other.get_by_test_id("toggle-import-btn").click()
        probe(other, "https://youtu.be/studio00002")
        other.get_by_test_id("yt-title-input").fill("Next interview")
        other.get_by_test_id("yt-import-submit-btn").click()
        expect(other.locator("#yt-import-pct-label")).to_have_text("15%")
        route.fulfill(response=response)
        expect_saved(page, root, downloads=2)
        # Finishing the delayed job must leave the next job resumable.
        other.reload()
        expect(other.locator("#yt-import-pct-label")).to_have_text("15%")
        expect(other.get_by_test_id("yt-title-input")).to_have_value("Next interview")
        (root / "download").unlink()
        next_clip = "yt-full-" + b"studio00002".hex()
        expect(other.get_by_test_id("clip-item-" + next_clip)).to_be_visible(timeout=10000)


def check_submission_recovery(browser, fault):
    with session(browser) as (page, root, _):
        el = page.get_by_test_id
        (root / "download").touch()
        prepare(page)
        submissions = []
        page.on("request", lambda r: submissions.append(r) if r.url.endswith("/api/import/clip") else None)

        def interrupt(route):
            if fault != "before":
                response = route.fetch()
                assert response.status == 202
            if fault == "early":
                page.reload(wait_until="domcontentloaded")
            route.abort("connectionreset")

        page.route("**/api/import/clip", interrupt, times=1)
        el("yt-import-submit-btn").click()
        if fault == "before":
            expect(el("yt-import-submit-btn")).to_have_text("重试导入", timeout=8000)
            assert not (root / "downloads").exists()
            el("yt-import-submit-btn").click()
        expect(page.locator("#yt-import-pct-label")).to_have_text("15%", timeout=10000)
        expect(el("yt-import-error")).to_have_count(0)
        expect(el("yt-title-input")).to_have_value("My interview")
        expect(el("yt-kind-select")).to_have_value("interview")
        expect(el("yt-keep-video")).to_be_checked()
        (root / "download").unlink()
        expect_saved(page, root)
        assert len(submissions) == (2 if fault == "before" else 1)


def check_finish_keyboard(browser, action):
    with session(browser, existing=True) as (page, root, _):
        play = page.get_by_test_id("play-toggle-btn")
        audio = []
        page.on("request", lambda r: audio.append(r.url) if "/audio.wav" in r.url else None)
        (root / "download").touch()
        save(page)
        expect(page.locator("#yt-import-pct-label")).to_have_text("15%")
        # Downloading leaves the current lesson usable. Hold its audio response
        # until the library refresh, when pause must still work but play must not.
        old = []
        if action == "click":
            page.route(f"**/clips/{CLIP_FIXTURES[0]['id']}/segments/*/audio.wav*", old.append)
            with page.expect_request("**/audio.wav*"):
                page.keyboard.press("Control+Space")
        pending = []
        page.route("**/api/clips", pending.append, times=1)
        with page.expect_request("**/api/clips"):
            (root / "download").unlink()
        if action == "click":
            expect(play).to_be_enabled()
            play.click()
            expect(play).to_be_disabled()
            old.pop().continue_()
            page.keyboard.press("Control+Space")
            page.locator("#waveform-canvas-wrap").click()
            page.get_by_test_id("start-blind-btn").click()
        else:
            page.keyboard.press(action)
        expect(page.get_by_test_id("yt-import-progress")).to_be_visible()
        expect(page.get_by_test_id("dictation-input")).to_have_count(0)
        if action == "click":
            with page.expect_request("**/audio.wav*"):
                pending.pop().continue_()
            assert len(audio) == 2 and f"/clips/{CLIP}/" in audio[-1], audio
        else:
            pending.pop().continue_()
        if action == "Enter":
            expect_saved(page, root)
        else:
            expect(page.get_by_test_id("dictation-input")).to_be_visible()
        expect(page.locator("#topbar-clip-title")).to_have_text("My interview")
        expect(play).to_be_enabled()


def check_disconnect(browser, failures):
    with session(browser) as (page, root, _):
        def fail(route):
            if failures == 1:
                route.fulfill(status=503, json={"error_code": "service"})
            else:
                route.abort("connectionreset")

        page.route("**/api/import/jobs/*", fail, times=failures)
        if failures > 3:
            (root / "download").touch()
        save(page)
        if failures > 3:
            check = page.get_by_test_id("yt-reconnect")
            expect(check).to_be_enabled(timeout=10000)
            expect(page.get_by_test_id("yt-import-error")).to_have_count(0)
            (root / "download").unlink()
            page.unroute("**/api/import/jobs/*", fail)
            check.click()
        expect_saved(page, root)


def check_restart(browser, *, reused_id=False):
    with session(browser) as (page, root, restart):
        (root / "download").touch()
        old_id = save(page)
        expect(page.locator("#yt-import-pct-label")).to_have_text("15%")
        origin = page.url
        page.goto("about:blank")
        restart()
        # The new host's first job must not be mistaken for the lost one.
        response = page.request.post(origin + "api/import/clip", data={
            "url": "https://youtu.be/studio00002", "video_id": "studio00002", "title": "Other",
        })
        assert response.ok and response.json()["job_id"] != old_id
        old_url = origin + "api/import/jobs/" + old_id
        assert page.request.get(old_url).status == 404
        if reused_id:
            # Simulate an older host that has recycled the job number for another clip.
            recycled = {**response.json(), "job_id": old_id}
            page.route(old_url, lambda route: route.fulfill(json=recycled))
        page.goto(origin)
        el = page.get_by_test_id
        expect(el("yt-import-submit-btn")).to_have_text("重试导入")
        expect(el("yt-title-input")).to_have_value("My interview")
        expect(el("yt-kind-select")).to_have_value("interview")
        expect(el("yt-keep-video")).to_be_checked()
        (root / "download").unlink()
        other_url = origin + "api/import/jobs/" + response.json()["job_id"]
        deadline = time.monotonic() + 10
        while (other := page.request.get(other_url).json())["status"] == "running":
            assert time.monotonic() < deadline, other
            time.sleep(.05)
        assert other["status"] == "done", other
        el("yt-import-submit-btn").click()
        expect_saved(page, root, downloads=3)


def check_missing_after_commit(browser):
    with session(browser) as (page, root, _):
        def lose_job(route):
            response = route.fetch()
            if response.json()["status"] == "done":
                route.fulfill(status=404, json={"error": "job not found"})
            else:
                route.fulfill(response=response)

        page.route("**/api/import/jobs/*", lose_job)
        save(page)
        expect_saved(page, root)


def check_worker_failure(browser):
    with session(browser) as (page, root, _):
        el = page.get_by_test_id
        (root / "fail").touch()
        save(page)
        expect(el("yt-import-error")).to_contain_text("连接中断")
        expect(el("yt-title-input")).to_have_value("My interview")
        expect(el("yt-kind-select")).to_have_value("interview")
        expect(el("yt-keep-video")).to_be_checked()
        (root / "fail").unlink()
        el("yt-import-submit-btn").click()
        expect_saved(page, root, downloads=2)


if __name__ == "__main__":
    with sync_playwright() as driver:
        browser = driver.chromium.launch(headless=True, executable_path=CHROME_BIN or None)
        try:
            check_keyboard_and_codes(browser)
            for fault in ("lost", "early", "before"):
                check_submission_recovery(browser, fault)
            for action in ("Enter", "click", "Control+2"):
                check_finish_keyboard(browser, action)
            check_reload(browser)
            check_late_confirmation(browser)
            for failures in (1, 3, 20):
                check_disconnect(browser, failures)
            check_restart(browser)
            check_restart(browser, reused_id=True)
            check_missing_after_commit(browser)
            check_worker_failure(browser)
        finally:
            browser.close()
    print("Import recovery checks passed")
