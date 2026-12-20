"""Install the NSIS build and exercise the actual WebView2 app on a clean CI user."""

from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import threading
import shutil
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
from verify_e2e import CLIP_FIXTURES, ROOT, create_fictional_clip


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


@contextmanager
def local_mirror(archive):
    """Cut the first download short. Reject further requests after a successful retry."""
    hits = []

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            hits.append(self.path)
            if len(hits) > 2:
                self.send_error(503)
                return
            self.send_response(200)
            self.send_header("Content-Length", str(archive.stat().st_size))
            self.end_headers()
            with archive.open("rb") as src:
                if len(hits) == 1:
                    self.wfile.write(src.read(4096))
                    return
                shutil.copyfileobj(src, self.wfile)

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}/worker", hits
        finally:
            server.shutdown()
            thread.join()


PROBE = """() => fetch('/api/import/probe', {method: 'POST',
    headers: {'Content-Type':'application/json'},
    body: JSON.stringify({url:'https://www.youtube.com/watch?v=vl6jn-DdafM'})
}).then(res => res.status)"""


def exercise(playwright, exe, profile, restart, mirror):
    profile = profile.resolve()
    (profile / "EBWebView/DevToolsActivePort").unlink(missing_ok=True)
    env = dict(
        os.environ,
        MORA_WORKER_SOURCE=mirror,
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
            print(f"Library interactive in {time.monotonic() - start:.2f}s")
            assert page.evaluate("isSecureContext && !!navigator.mediaDevices")
            if not restart:
                test("start-blind-btn").click()
                field = test("dictation-input")
                field.fill(CLIP_FIXTURES[0]["segments"][0]["text"])
                field.press("Enter")
                expect(test("diff-verdict")).to_be_visible()
            test("stage-tab-3").click()
            if not restart:
                test("blindspot-phrase-input").fill("harbor studio")
                test("blindspot-note-input").fill("重启测试")
                test("blindspot-submit-btn").click()
            expect(test("blindspot-list")).to_contain_text("重启测试")
            if not restart:
                test("save-note-btn").click()
                expect(test("status-message")).to_have_text(re.compile("已保存到学习笔记|Saved to Study Notes"))
            else:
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
            if restart:
                test("note-play-btn").click()
                page.wait_for_function("""() => {
                    const audio = document.querySelector('[data-testid="note-audio"]');
                    return audio && audio.currentTime > 0.1;
                }""", timeout=8000)
                print("Study note audio played after desktop restart and emptying Trash")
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
            # Exercise the packaged binary, independently of video availability.
            if not restart:
                assert page.evaluate(PROBE) == 502, "Interrupted package should fail before probe"
                expect(test("stage-tab-4")).to_have_attribute("aria-pressed", "true")
            started = time.monotonic()
            page.evaluate("() => { (" + PROBE + ")().catch(() => {}); }")
            deadline = started + 180
            while time.monotonic() < deadline:
                workers = [
                    p for p in psutil.Process(app.pid).children()
                    if p.name().lower() == "mora-worker.exe"
                ]
                if workers:
                    break
                time.sleep(0.05)
            assert workers, "App did not start its verified worker"
            print("Preparation seconds", "cached" if restart else "fresh", time.monotonic() - started)
            assert not errors, errors
            close_window(app.pid)
            app.wait(timeout=15)
            assert app.returncode == 0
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
    print(f"Installer {installer.stat().st_size} bytes, SHA256 {digest}")
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        dest = Path(tmp) / "Mora 测试"
        # NSIS requires an unquoted /D argument at the end of the command line.
        subprocess.run(f'"{installer}" /S /D={dest}', check=True, timeout=180)
        assert not (dest / "worker/mora-worker.exe").exists()
        archive = ROOT / "src-tauri/worker-package/mora-worker.tar.xz"
        app_size = sum(p.stat().st_size for p in dest.rglob("*") if p.is_file())
        print("Installed app bytes", app_size)
        assert installer.stat().st_size <= 15_000_000
        create_fictional_clip(data / "clips", CLIP_FIXTURES[0])
        with local_mirror(archive) as (mirror, hits), sync_playwright() as playwright:
            for restart in (False, True):
                if restart:
                    # Reinstall the UI with a now unavailable mirror.
                    subprocess.run(f'"{installer}" /S /D={dest}', check=True, timeout=180)
                exercise(playwright, dest / "mora.exe", Path(tmp) / "profile", restart, mirror)
                assert hits == ["/worker", "/worker"], hits
        (worker,) = data.glob(".mora-tools-*/mora-worker.exe")
        subprocess.run([worker, "--help"], check=True, timeout=30)
        subprocess.run([worker.parent / "_internal/ffmpeg.exe", "-version"], check=True, timeout=15)
        subprocess.run([worker.parent / "_internal/deno.exe", "--version"], check=True, timeout=15)
        installed = sum(p.stat().st_size for p in worker.parent.rglob("*") if p.is_file())
        print("Tools bytes", archive.stat().st_size, "installed", installed)
        assert not (data / "clips" / CLIP_FIXTURES[0]["id"]).exists()
        from benchmark_worker import benchmark
        model = benchmark(worker)
        print("First use download bytes excluding media",
              installer.stat().st_size + archive.stat().st_size + model)
        print("Installed bytes excluding media", app_size + installed + model)
        print("UI-only update bytes", installer.stat().st_size, "tools transferred", 0)
        print("PASS installed app, synthetic microphone, playback and restart")


if __name__ == "__main__":
    main()
