"""Install the NSIS build and exercise the actual WebView2 app on a clean CI user."""

from concurrent.futures import ThreadPoolExecutor
import ctypes
from ctypes import wintypes
import hashlib
import json
import urllib.request
import os
import re
from pathlib import Path
import subprocess
import sys
import tempfile
import time

import psutil
from playwright.sync_api import Error as PlaywrightError, expect, sync_playwright
from verify_dictionary import CAMBRIDGE, click_word
from verify_e2e import CLIP_FIXTURES, ROOT, create_fictional_clip
from verify_theme import check_instant_theme, expect_theme


def close_window(pid):
    # CDP key events stay inside the renderer. Close the native window instead.
    user32 = ctypes.windll.user32
    callback = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    user32.IsWindowVisible.argtypes = [wintypes.HWND]
    user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    user32.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]

    @callback
    def visit(window, _):
        owner = wintypes.DWORD()
        user32.GetWindowThreadProcessId(window, ctypes.byref(owner))
        if owner.value == pid and user32.IsWindowVisible(window):
            title = ctypes.create_unicode_buffer(100)
            user32.GetWindowTextW(wintypes.HWND(window), title, len(title))
            if title.value == "Mora":
                if not user32.PostMessageW(window, 0x0010, 0, 0):
                    print("WM_CLOSE failed", ctypes.windll.kernel32.GetLastError())
        return True

    user32.EnumWindows(visit, 0)


def connect(playwright, app, profile):
    deadline = time.monotonic() + 45
    local = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    last_error = None
    while time.monotonic() < deadline:
        if app.poll() is not None:
            raise RuntimeError(f"Mora exited early with code {app.returncode}")
        try:
            # WebView2 chooses a free loopback port and records it in the
            # isolated user profile after the DevTools server has started.
            active = profile / "EBWebView" / "DevToolsActivePort"
            port = int(active.read_text().partition("\n")[0])
            with local.open(f"http://127.0.0.1:{port}/json/version", timeout=2) as response:
                endpoint = json.load(response)["webSocketDebuggerUrl"]
            browser = playwright.chromium.connect_over_cdp(endpoint, timeout=10000)
        except (OSError, KeyError, ValueError, PlaywrightError) as exc:
            last_error = exc
            time.sleep(0.25)
            continue
        context = browser.contexts[0]
        page = context.pages[0] if context.pages else context.wait_for_event("page")
        print("Connected to WebView2", browser.version, page.url)
        return page
    for child in psutil.Process(app.pid).children(recursive=True):
        with child.oneshot():
            try:
                flags = [
                    v for v in child.cmdline()
                    if v.startswith(("--type=", "--remote-debugging-port="))
                ]
                print("WebView child", child.name(), flags)
            except psutil.Error:
                continue
    raise TimeoutError(f"WebView2 debugging endpoint unavailable: {last_error}")


def verify_cambridge(page):
    sentence = page.get_by_test_id("deep-segment-text")
    sentence.scroll_into_view_if_needed()
    click_word(page, sentence, "meeting")
    link = page.get_by_test_id("word-cambridge")
    target = CAMBRIDGE + "meeting"
    expect(link).to_have_attribute("href", target)
    original = page.url
    previous = set(psutil.pids())

    def wait_for_browser():
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            for pid in set(psutil.pids()) - previous:
                try:
                    process = psutil.Process(pid)
                    name = process.name().lower()
                    if name in {"msedge.exe", "chrome.exe", "firefox.exe"} and target in process.cmdline():
                        return name
                except psutil.Error:
                    continue
            time.sleep(0.01)
        raise AssertionError("No external browser received the Cambridge entry URL")

    # A browser may launch a short-lived process to forward the URL to an existing instance.
    with ThreadPoolExecutor(max_workers=1) as monitor:
        browser = monitor.submit(wait_for_browser)
        link.click()
        print("Cambridge entry received by", browser.result(), target)
    expect(page).to_have_url(original)
    assert page.context.pages == [page], "Cambridge opened inside WebView2"
    page.keyboard.press("Escape")


def exercise(playwright, exe, profile, restart):
    profile = profile.resolve()
    (profile / "EBWebView/DevToolsActivePort").unlink(missing_ok=True)
    env = dict(
        os.environ,
        WEBVIEW2_USER_DATA_FOLDER=str(profile),
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=(
            "--remote-debugging-port=0 --remote-debugging-address=127.0.0.1 "
            "--disable-gpu --disable-backgrounding-occluded-windows "
            "--disable-renderer-backgrounding --use-fake-device-for-media-stream "
            "--use-fake-ui-for-media-stream --mute-audio"
        ),
    )
    start = time.monotonic()
    with subprocess.Popen([exe], env=env) as app:
        try:
            page = connect(playwright, app, profile)
            page.on("console", lambda msg: print("WebView", msg.type, msg.text[:300]))
            page.on("requestfailed", lambda req: print("Request failed", req.url, req.failure))
            errors = []
            page.on("pageerror", lambda e: errors.append(str(e)))
            test = page.get_by_test_id
            if restart:
                expect(test("stage-tab-4")).to_have_attribute("aria-pressed", "true", timeout=20000)
                expect(test("cue-tab-3")).to_have_attribute("aria-pressed", "true")
                expect(test("record-btn")).not_to_have_class(re.compile(r".*btn-danger-active.*"))
            else:
                test("clip-item-" + CLIP_FIXTURES[0]["id"]).click(timeout=20000)
            launch = "Restart" if restart else "First launch"
            print(f"{launch} to interactive library {time.monotonic() - start:.3f}s")
            assert page.evaluate("isSecureContext && !!navigator.mediaDevices")
            page.emulate_media(color_scheme="light", reduced_motion="no-preference")
            if not restart:
                test("start-blind-btn").click()
                expect(test("waveform-time")).to_have_text(re.compile(r"^00:0(?:0\.[1-9]|[1-9]\.)"), timeout=8000)
                print(f"Launch to 0.1s synthetic first sentence playback {time.monotonic() - start:.3f}s")
                field = test("dictation-input")
                field.fill(CLIP_FIXTURES[0]["segments"][0]["text"])
                field.press("Enter")
                expect(test("diff-verdict")).to_be_visible()
                expect_theme(page, "system", "light")
                check_instant_theme(page)
                print("Instant theme switch verified")
            expect_theme(page, "dark", "dark")
            print(f"{launch} dark theme verified")
            test("stage-tab-3").click()
            if not restart:
                test("blindspot-phrase-input").fill("harbor studio")
                test("blindspot-note-input").fill("重启测试")
                test("blindspot-submit-btn").click()
            expect(test("blindspot-list")).to_contain_text("重启测试")
            if not restart:
                # Hold Enter across the transition back to a focused Delete button.
                remove = page.locator('[data-testid^="delete-blindspot-"]').first
                remove.focus()
                page.keyboard.press("Control+k")
                test("cmd-palette-input").fill("1.0")
                expect(page.locator('[data-command-id="speed-1"]')).to_have_attribute("aria-selected", "true")
                page.keyboard.down("Enter")
                expect(remove).to_be_focused()
                page.keyboard.down("Enter")
                page.keyboard.up("Enter")
                # Reverse Tab used to focus Delete behind the open palette in WebView2.
                page.keyboard.press("Control+k")
                expect(test("cmd-palette-input")).to_be_focused()
                page.keyboard.press("Shift+Tab")
                expect(test("cmd-palette-input")).to_be_focused()
                page.keyboard.press("Enter")
                expect(test("stage-view-1")).to_be_visible()
                test("stage-tab-3").click()
                expect(test("blindspot-list")).to_contain_text("重启测试")
                test("blindspot-phrase-input").fill("HARBOR STUDIO")
                test("blindspot-submit-btn").click()
                expect(test("blindspot-note-input")).to_have_value("重启测试")
                test("note-options").click()
                test("new-note-comment").fill("记住原声")
                test("new-note-comment").press("Control+s")
                expect(test("status-message")).to_have_text(re.compile("已保存到学习笔记|Saved to Study Notes"))
            else:
                verify_cambridge(page)
                # Exercise the DELETE body through WebView2's virtual origin.
                test("stage-tab-1").click()
                clip_id = CLIP_FIXTURES[0]["id"]
                test("trash-" + clip_id).press("Enter")
                expect(test("clip-item-" + clip_id)).to_have_count(0)
                test("toggle-trash").click()
                test("empty-trash").click()
                test("confirm-empty-trash").click()
                expect(test("trash-list")).to_contain_text(re.compile("回收站为空|Trash is empty"))
            test("open-notes-btn").click()
            expect(test("note-sentence")).to_have_text(CLIP_FIXTURES[0]["segments"][0]["text"])
            expect(test("note-comment")).to_have_value("记住原声")
            if restart:
                play_start = time.monotonic()
                test("note-play-btn").click()
                page.wait_for_function("""() => {
                    const audio = document.querySelector('[data-testid="note-audio"]');
                    return audio && audio.currentTime > 0.1;
                }""", timeout=8000)
                print(f"After restart and emptying Trash, note click to 0.1s playback "
                      f"{time.monotonic() - play_start:.3f}s")
            test("close-notes-btn").click()
            if not restart:
                test("stage-tab-4").click()
                test("record-btn").click()
                page.wait_for_selector("#record-btn.btn-danger-active", timeout=8000)
                page.wait_for_timeout(1800)
                test("record-btn").click()
                expect(test("fluency-metrics")).to_be_visible(timeout=10000)
                test("playback-self-btn").click()
                page.wait_for_selector("#playback-self-btn.btn-primary", timeout=2000)

                mic_input = test("mic-input")
                expect(mic_input).to_be_visible(timeout=10000)
                devices = mic_input.locator("option[value]:not([value=''])")
                expect(devices.first).to_be_attached(timeout=10000)
                chosen = devices.first.get_attribute("value")
                assert chosen, "No concrete microphone device exposed"
                mic_input.select_option(chosen)
                expect(mic_input).to_have_value(chosen)
                page.evaluate("""() => {
                    const media = navigator.mediaDevices, gum = media.getUserMedia.bind(media);
                    window.__moraMute = false;
                    media.getUserMedia = async (constraints) => {
                        const stream = await gum(constraints), track = stream.getAudioTracks()[0];
                        window.__moraDevice = track.getSettings().deviceId;
                        if (window.__moraMute) track.enabled = false;
                        return stream;
                    };
                }""")
                record, level = test("record-btn"), test("mic-level")
                record.click()
                expect(record).to_have_class(re.compile(r".*btn-danger-active.*"), timeout=8000)
                assert page.evaluate("window.__moraDevice") == chosen
                expect(level).to_have_attribute("aria-valuenow", re.compile(r"^([1-9]\d?|100)$"), timeout=10000)
                page.wait_for_timeout(1800)
                record.click()
                expect(test("fluency-metrics")).to_be_visible(timeout=10000)
                page.evaluate("() => { window.__moraMute = true; }")
                record.click()
                expect(record).to_have_class(re.compile(r".*btn-danger-active.*"), timeout=8000)
                expect(level).to_have_attribute("aria-valuenow", "0", timeout=10000)
                page.wait_for_timeout(1800)
                record.click()
                expect(test("mic-issue")).to_be_visible(timeout=10000)
                expect(test("fluency-metrics")).to_have_count(0)
            # Exercise the installed Rust-to-worker route without depending on
            # a public video remaining available in CI. No probe result is needed.
            if not restart:
                page.evaluate("""() => {
                    fetch('/api/import/probe', {method: 'POST',
                      headers: {'Content-Type': 'application/json'},
                      body: JSON.stringify({url:'https://www.youtube.com/watch?v=vl6jn-DdafM'})
                    }).catch(() => {});
                }""")
                deadline = time.monotonic() + 10
                while time.monotonic() < deadline:
                    workers = [
                        p for p in psutil.Process(app.pid).children()
                        if p.name().lower() == "mora-worker.exe"
                    ]
                    if workers:
                        break
                    time.sleep(0.05)
                assert workers, "Installed app did not start its worker"
            assert not errors, errors
            close_window(app.pid)
            app.wait(timeout=15)
            assert app.returncode == 0
            if not restart:
                _, alive = psutil.wait_procs(workers, timeout=5)
                assert not alive, "Import worker survived window close"
                print("Desktop worker stopped on window close")
        finally:
            if app.poll() is None:
                close_window(app.pid)
                try:
                    app.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    app.kill()


def tool_files(directory):
    files = {}
    for path in directory.rglob("*"):
        if path.is_file():
            stat = path.stat()
            files[path] = (stat.st_size, stat.st_ino, stat.st_mtime_ns)
    return files


def main():
    if sys.platform != "win32" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted":
        raise SystemExit("Run only on a disposable GitHub-hosted Windows runner")
    data = Path(os.environ["LOCALAPPDATA"]) / "com.yucben.mora"
    if data.exists():
        raise FileExistsError(data)
    bundle = ROOT / "src-tauri/target/release/bundle/nsis"
    (installer,) = bundle.glob("*-setup.exe")
    with installer.open("rb") as f:
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    installer.with_suffix(".exe.sha256").write_text(
        f"{digest}  {installer.name}\n", encoding="ascii"
    )
    installer_bytes = installer.stat().st_size
    print(f"Full NSIS installer {installer_bytes} bytes, SHA256 {digest}")
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        dest = Path(tmp) / "Mora 测试"
        # NSIS requires an unquoted /D argument at the end of the command line.
        subprocess.run(f'"{installer}" /S /D={dest}', check=True, timeout=180)
        worker = dest / "worker/mora-worker.exe"
        subprocess.run([worker, "--help"], check=True, timeout=30)
        subprocess.run([worker.parent / "_internal/ffmpeg.exe", "-version"], check=True, timeout=15)
        subprocess.run([worker.parent / "_internal/deno.exe", "--version"], check=True, timeout=15)
        installed = sum(p.stat().st_size for p in dest.rglob("*") if p.is_file())
        print("Installed bytes", installed)
        app = dest / "mora.exe"
        print("Installed UI executable bytes", app.stat().st_size)
        tools = tool_files(worker.parent)
        print("Worker bytes", sum(size for size, _, _ in tools.values()))
        create_fictional_clip(data / "clips", CLIP_FIXTURES[0])
        with sync_playwright() as playwright:
            for restart in (False, True):
                exercise(playwright, app, Path(tmp) / "profile", restart)
                assert tool_files(worker.parent) == tools, "Installed tools changed"
        print(f"Unchanged file IDs, sizes and timestamps across restart for {len(tools)} tool files")
        assert not (data / "clips" / CLIP_FIXTURES[0]["id"]).exists()
        from benchmark_worker import benchmark
        model, media = benchmark(worker)
        print("Installer plus cached model bytes excluding media and WebView2", installer_bytes + model)
        print("Including sample media bytes, excluding WebView2", installer_bytes + model + media)
        print("Installed bytes including model", installed + model)
        print("PASS installed app, synthetic microphone, playback and restart")


if __name__ == "__main__":
    main()
