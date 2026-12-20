#!/usr/bin/env python3
"""Run after cargo build --release. Uses only a temporary, synthetic library.

On Linux also measure each request in a fresh host. rchar counts logical reads
(including request and JSON overhead), VmHWM is peak resident memory for that
host process. Neither includes the browser, Python fixture writer or page cache.
"""
import contextlib
import json
import subprocess
import tempfile
import urllib.request
from pathlib import Path

from playwright.sync_api import expect, sync_playwright
from verify_e2e import (CHROME_BIN, HOST_BIN, SAMPLE_RATE, SHOT_DIR, UI_DIR,
                        check_layout_metrics, free_port, wait_health, write_synthetic_wav)


@contextlib.contextmanager
def host(root):
    port = free_port()
    base = f"http://127.0.0.1:{port}"
    with subprocess.Popen([str(HOST_BIN), "--host", "127.0.0.1", "--port", str(port),
                           "--data-dir", str(root), "--ui-dir", str(UI_DIR)],
                          stdout=subprocess.DEVNULL) as process:
        try:
            wait_health(base)
            yield base, Path(f"/proc/{process.pid}")
        finally:
            process.terminate()


OFFSET = 3_000_000
DURATION = 7_200_000


def seed(root):
    # Use the identical six seconds of signal at 50:00 in a sparse two-hour WAV.
    long = root / "interview"
    short = root / "excerpt"
    long.mkdir()
    short.mkdir()
    write_synthetic_wav(short / "audio.wav", 6000, 252)
    signal = (short / "audio.wav").read_bytes()
    header = bytearray(signal[:44])
    size = DURATION * SAMPLE_RATE * 2 // 1000
    header[4:8] = (size + 36).to_bytes(4, 'little')
    header[40:44] = size.to_bytes(4, 'little')
    with (long / "audio.wav").open("wb") as stream:
        stream.write(header)
        stream.seek(44 + OFFSET * SAMPLE_RATE * 2 // 1000)
        stream.write(signal[44:])
        stream.truncate(44 + size)

    def sentence(key, start, end):
        return dict(id=key, original_start_ms=start, original_end_ms=end,
                    text=f"Fictional phrase number {key}.")

    def passage(offset):
        return [sentence(key, offset + start, offset + end)
                for key, start, end in [(92, 0, 1600), (3, 1900, 4000), (27, 4250, 5700)]]

    common = dict(source="Synthetic", kind="interview")
    (short / "segments.json").write_text(json.dumps(dict(
        **common, id=short.name, title="Short excerpt", duration_ms=6000, segments=passage(0))))
    chapters = [dict(start_sec=600, end_sec=900, title="Origins"),
                dict(start_sec=3000, end_sec=3300, title="Later years")]
    video = dict(video_id="abcDEFGHIJK", url="https://youtu.be/abcDEFGHIJK", title="Interview",
                 channel="Synthetic", duration_sec=7200, chapters=chapters, has_video=False)
    before = [sentence(key, minute * 60000, minute * 60000 + 2700)
              for key, minute in [(61, 0), (42, 10), (5, 12), (37, 15)]]
    (long / "segments.json").write_text(json.dumps(dict(
        **common, id=long.name, title="Interview", duration_ms=DURATION,
        youtube=video, segments=before + passage(OFFSET))))


def measure(root, name, suffix=""):
    with host(root) as (base, proc):
        def counter(filename, field):
            for line in (proc / filename).read_text().splitlines():
                if line.startswith(field + ":"):
                    return int(line.split()[1])
            raise AssertionError(field)
        linux = (proc / "io").is_file()
        if linux:
            start = counter("io", "rchar")
        with urllib.request.urlopen(f"{base}/api/clips/{name}{suffix}", timeout=20) as response:
            body = response.read()
        if linux:
            reads = counter("io", "rchar") - start
            peak = counter("status", "VmHWM")
            print(name, suffix or "overview", "logical bytes", reads, "peak KiB", peak, flush=True)
            assert peak < 64 * 1024
            if suffix:
                assert reads < 100_000
        return body, reads if linux else 0


def compare_audio(root):
    for name, offset in [("excerpt", 0), ("interview", OFFSET)]:
        cold, first = measure(root, name)
        warm, second = measure(root, name)
        assert json.loads(cold)["waveform_peaks"] == json.loads(warm)["waveform_peaks"]
        assert second < 32_768
        if first:
            assert first >= (root / name / "audio.wav").stat().st_size
        bounds = json.loads(measure(root, name, "/segments/3/waveform?pad_start_ms=500&pad_end_ms=500")[0])
        assert (bounds["start_ms"], bounds["end_ms"]) == (offset + 1750, offset + 4125)
    for speed in (1, 0.8, 1.2):
        suffix = f"/segments/3/audio.wav?pad_start_ms=500&pad_end_ms=500&speed={speed}"
        short, _ = measure(root, "excerpt", suffix)
        long, _ = measure(root, "interview", suffix)
        assert short == long, speed
        if speed == 1:
            assert len(long) == 44 + (4125 - 1750) * 32
            assert long[44:46] == long[-2:] == b"\0\0"
            assert any(long[44:44 + 150 * 32]) and any(long[-125 * 32:])
        print("identical loop WAV bytes", len(long), "speed", speed)


def verify_ranges(page, base):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(base, wait_until="networkidle")
    item = page.get_by_test_id
    item("clip-item-interview").click()
    preset = item("range-preset")
    expect(preset).to_contain_text("Origins")
    item("range-start").fill("121:00")
    item("range-practice").click()
    expect(item("status-message")).to_contain_text("2:00:00")
    item("range-start").fill("01:00")
    item("range-end").fill("02:00")
    item("range-practice").click()
    expect(item("status-message")).to_contain_text("没有句段")
    preset.select_option("1")
    expect(item("range-start")).to_have_value("10:00")
    expect(item("range-end")).to_have_value("15:00")
    check_layout_metrics(page, "ranges")
    item("range-practice").scroll_into_view_if_needed()
    page.screenshot(path=SHOT_DIR / "ranges.png")
    item("range-practice").click()
    counter = item("segment-counter")
    expect(counter).to_have_text("01/02")
    item("prev-seg-btn").click()
    expect(counter).to_have_text("01/02")
    item("next-seg-btn").click()
    expect(counter).to_have_text("02/02")
    item("next-seg-btn").click()
    expect(counter).to_have_text("02/02")
    draft = page.locator("#dictation-input")
    draft.fill("first draft")
    done = item("segment-complete")
    done.check()
    expect(item("stage-count")).to_have_text("1/7 · 14%")
    page.keyboard.press("Control+1")
    highlighted = page.locator(".seg-preview-item.in-slice")
    expect(highlighted).to_have_count(2)
    item("slice-end-select").select_option(index=0)
    expect(highlighted).to_have_count(1)
    expect(highlighted).to_contain_text("Fictional phrase number 61")
    item("range-start").fill("12:00")
    item("range-end").fill("20:00")
    item("range-practice").click()
    expect(done).to_be_checked()
    expect(counter).to_have_text("01/02")
    expect(item("stage-count")).to_have_text("1/7 · 14%")
    expect(draft).to_have_value("")
    draft.fill("second draft")
    page.keyboard.down("Alt")
    page.reload(wait_until="networkidle")
    page.keyboard.up("Alt")
    expect(draft).to_have_value("second draft")
    expect(page.locator("body")).not_to_contain_text("Fictional phrase")
    expect(done).to_be_checked()
    page.keyboard.press("Control+1")
    item("resume-interview").click()
    expect(draft).to_have_value("second draft")
    page.keyboard.press("Control+1")
    preset.select_option("1")
    item("range-practice").click()
    expect(counter).to_have_text("02/02")
    expect(draft).to_have_value("first draft")
    page.keyboard.press("Control+4")
    expect(item("stage-view-4")).to_be_visible()
    page.keyboard.press("Control+1")
    item("range-start").fill("50:00")
    item("range-jump").click()
    expect(counter).to_have_text("05/07")
    expect(done).not_to_be_checked()
    draft.fill("fifty minutes")
    page.keyboard.press("Control+1")
    preset.select_option("2")
    item("range-practice").click()
    expect(counter).to_have_text("01/03")
    expect(draft).to_have_value("")
    page.keyboard.press("Control+1")
    item("locale-toggle").click()
    preset.select_option("0")
    item("range-practice").scroll_into_view_if_needed()
    page.screenshot(path=SHOT_DIR / "continuous.png")
    item("range-practice").click()
    expect(counter).to_have_text("05/07")
    expect(draft).to_have_value("fifty minutes")
    page.keyboard.press("Control+1")
    preset.select_option("1")
    item("range-practice").click()
    expect(item("stage-view-4")).to_be_visible()
    expect(counter).to_have_text("02/02")
    expect(page.locator("body")).not_to_contain_text("Fictional phrase")
    assert not errors, errors
    print("PASS chapters, overlapping ranges, drafts, shared progress, restart and minute 50")


def main():
    SHOT_DIR.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        seed(root)
        compare_audio(root)
        with host(root) as (base, _), sync_playwright() as driver:
            browser = driver.chromium.launch(executable_path=CHROME_BIN or None)
            try:
                verify_ranges(browser.new_page(viewport={"width": 1024, "height": 768}), base)
            finally:
                browser.close()


if __name__ == "__main__":
    main()
