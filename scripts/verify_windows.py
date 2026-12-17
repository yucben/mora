"""Install the NSIS build and exercise the actual WebView2 app on a clean CI user."""

import ctypes
from ctypes import wintypes
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from playwright.sync_api import expect, sync_playwright
from verify_e2e import CLIP_FIXTURES, ROOT, create_fictional_clip, free_port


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
            user32.PostMessageW(window, 0x0010, 0, 0)  # WM_CLOSE
        return True

    user32.EnumWindows(visit, 0)


def connect(playwright, app, port):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        if app.poll() is not None:
            raise RuntimeError(f"Mora exited early with code {app.returncode}")
        try:
            browser = playwright.chromium.connect_over_cdp(
                f"http://127.0.0.1:{port}", timeout=2000
            )
        except Exception:
            time.sleep(0.25)
            continue
        context = browser.contexts[0]
        return context.pages[0] if context.pages else context.wait_for_event("page")
    raise TimeoutError("WebView2 did not start")


def exercise(playwright, exe, profile, restart):
    port = free_port()
    env = dict(
        os.environ,
        WEBVIEW2_USER_DATA_FOLDER=str(profile),
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=(
            f"--remote-debugging-port={port} --use-fake-device-for-media-stream "
            "--use-fake-ui-for-media-stream --mute-audio"
        ),
    )
    start = time.monotonic()
    with subprocess.Popen([exe], env=env) as app:
        try:
            page = connect(playwright, app, port)
            errors = []
            page.on("pageerror", lambda e: errors.append(str(e)))
            test = page.get_by_test_id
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
                test("stage-tab-4").click()
                test("record-btn").click()
                page.wait_for_selector("#record-btn.btn-danger-active", timeout=8000)
                page.wait_for_timeout(1800)
                test("record-btn").click()
                expect(test("fluency-metrics")).to_be_visible(timeout=10000)
                test("playback-self-btn").click()
                page.wait_for_selector("#playback-self-btn.btn-primary", timeout=2000)
            assert not errors, errors
            close_window(app.pid)
            app.wait(timeout=15)
            assert app.returncode == 0
        finally:
            if app.poll() is None:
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
    with tempfile.TemporaryDirectory() as tmp:
        dest = Path(tmp) / "Mora 测试"
        # NSIS requires an unquoted /D argument at the end of the command line.
        subprocess.run(f'"{installer}" /S /D={dest}', check=True, timeout=180)
        worker = dest / "worker/mora-worker.exe"
        subprocess.run([worker, "--help"], check=True, timeout=30)
        print("Installed bytes", sum(p.stat().st_size for p in dest.rglob("*") if p.is_file()))
        create_fictional_clip(data / "clips", CLIP_FIXTURES[0])
        with sync_playwright() as playwright:
            for restart in (False, True):
                exercise(playwright, dest / "mora.exe", Path(tmp) / "profile", restart)
        print("PASS installed app, synthetic microphone, playback and restart")


if __name__ == "__main__":
    main()
