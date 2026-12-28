#!/usr/bin/env python3
"""
Deterministic end-to-end verification lever for English Study.

Starts the real release `study-host` binary against two short fictional English clips synthesized
at runtime with the Python standard library in an isolated temporary directory (16 kHz mono WAV
with amplitude variation, original text and metadata). Drives all 4 stages in headless Chromium
via Playwright across `zh` and `en` locales and `1024x700` / `1280x800` viewports, asserts zero
console/page/HTTP errors, zero horizontal overflow, zero-leakage Spoiler Guard, live locale
hot-switch state preservation, bilingual Ctrl+K search, structured Rust Coach & Fluency
diagnostics, and captures screenshots for visual review.

Run (uses Playwright's bundled Chromium unless PLAYWRIGHT_CHROMIUM_PATH is set):
  uv run --with playwright python3 scripts/verify_e2e.py
"""

from __future__ import annotations
import base64
import json
import math
import os
import shutil
import socket
import struct
import subprocess
import tempfile
import time
import urllib.request
import wave
from pathlib import Path
from playwright.sync_api import expect, sync_playwright

ROOT = Path(__file__).resolve().parent.parent
HOST_BIN = ROOT / "target" / "release" / "study-host"
UI_DIR = ROOT / "ui"
SHOT_DIR = Path(
    os.environ.get("VERIFY_SHOT_DIR") or (Path(tempfile.gettempdir()) / "englishStudy_verify")
)
CHROME_BIN = os.environ.get("PLAYWRIGHT_CHROMIUM_PATH", "").strip()

SAMPLE_RATE = 16000
# Segment 2 keeps a spoken contraction + the "keep it together" idiom, and puts
# "something" at index 1 and a possessive name at index len(words)//2 so the
# existing omission-diff assertions still exercise both inline-diff tiers.
SEG2_TEXT = (
    "There's something steadying about the simple way that "
    "Nora's team learns to keep it together daily."
)
CLIP_FIXTURES = [
    {
        "id": "atlas-dialogue-owen",
        "title": "Atlas Studio · A Quiet Practice",
        "source": "Atlas Audio Archive (Fictional)",
        "kind": "interview",
        "duration_ms": 13400,
        "pitch_hz": 170.0,
        "proper_nouns": ["Nora", "Atlas", "Harbor"],
        "segments": [
            {
                "id": 1,
                "original_start_ms": 0,
                "original_end_ms": 2500,
                "padded_start_ms": 0,
                "padded_end_ms": 2600,
                "text": "Thanks for meeting me at the harbor studio.",
            },
            {
                "id": 2,
                "original_start_ms": 2800,
                "original_end_ms": 7200,
                "padded_start_ms": 2700,
                "padded_end_ms": 7350,
                "text": SEG2_TEXT,
            },
            {
                "id": 3,
                "original_start_ms": 7400,
                "original_end_ms": 10200,
                "padded_start_ms": 7350,
                "padded_end_ms": 10350,
                "text": "We rehearse the opening lines until the whole room settles down.",
            },
            {
                "id": 4,
                "original_start_ms": 10400,
                "original_end_ms": 13100,
                "padded_start_ms": 10350,
                "padded_end_ms": 13250,
                "text": "Then everyone walks back out into the bright morning air.",
            },
        ],
    },
    {
        "id": "beacon-briefing-harbor",
        "title": "Beacon Briefing · Harbor Ferry Update",
        "source": "Beacon Wire (Fictional)",
        "kind": "news",
        "duration_ms": 8000,
        "pitch_hz": 205.0,
        "proper_nouns": ["Beacon", "Harbor", "Ferry"],
        "segments": [
            {
                "id": 1,
                "original_start_ms": 0,
                "original_end_ms": 3700,
                "padded_start_ms": 0,
                "padded_end_ms": 3800,
                "text": "The harbor ferry resumed its morning route after a brief inspection.",
            },
            {
                "id": 2,
                "original_start_ms": 3900,
                "original_end_ms": 7400,
                "padded_start_ms": 3800,
                "padded_end_ms": 7500,
                "text": "Officials said the next crossing would leave on schedule.",
            },
        ],
    },
]


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait_health(base_url: str, timeout_s: float = 10.0) -> None:
    deadline = time.time() + timeout_s
    while time.time() < deadline:
        try:
            with urllib.request.urlopen(f"{base_url}/api/health", timeout=1.0) as r:
                if r.status == 200:
                    data = json.loads(r.read())
                    if data.get("ok") is True:
                        return
        except Exception:
            pass
        time.sleep(0.1)
    raise RuntimeError(f"study-host did not become healthy at {base_url}")


def read_proc_rss_kb(pid: int) -> int:
    try:
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith("VmRSS:"):
                return int(line.split()[1])
    except Exception:
        pass
    return 0


def verify_structured_backend(
    base_url: str, clip_id: str, wav_path: Path, seg_start_ms: int, seg_end_ms: int, seg_id: int
) -> dict:
    # 1. Verify structured Coach codes & cadence_items
    with urllib.request.urlopen(
        f"{base_url}/api/clips/{clip_id}/segments/{seg_id}/coach", timeout=5.0
    ) as r:
        assert r.status == 200
        coach = json.loads(r.read())
    assert coach.get("cadence_items"), f"Expected structured cadence_items: {coach}"
    assert all(item.get("code") for item in coach["cadence_items"]), "Every cadence_item must carry a code"
    assert any(n.get("code") == "contraction" for n in coach.get("contractions", [])), "Expected contraction code"
    assert any(n.get("code") == "chunk_keep_it_together" for n in coach.get("chunks", [])), "Expected chunk code"

    # 2. Verify structured Fluency flags on real audio + 650ms stall
    with wave.open(str(wav_path), "rb") as wf:
        sr = wf.getframerate()
        raw = wf.readframes(wf.getnframes())
    n = len(raw) // 2
    samples = [s / 32768.0 for s in struct.unpack(f"<{n}h", raw)]
    s_i = int(seg_start_ms * sr / 1000)
    e_i = int(seg_end_ms * sr / 1000)
    seg_pcm = samples[s_i:e_i]

    def post_pcm(floats: list[float]) -> dict:
        payload = struct.pack(f"<{len(floats)}f", *floats)
        req = urllib.request.Request(
            f"{base_url}/api/clips/{clip_id}/segments/{seg_id}/fluency",
            data=payload,
            method="POST",
            headers={"Content-Type": "application/octet-stream", "X-Sample-Rate": str(sr)},
        )
        with urllib.request.urlopen(req, timeout=5.0) as r:
            assert r.status == 200
            return json.loads(r.read())

    native_res = post_pcm(seg_pcm)
    assert native_res["passed"] is True, f"Native self-match should pass: {native_res}"
    assert native_res.get("structured_flags") == [], "Native self-match must have 0 structured_flags"

    mid = len(seg_pcm) // 2
    stalled = seg_pcm[:mid] + [0.0] * int(sr * 0.65) + seg_pcm[mid:]
    stall_res = post_pcm(stalled)
    assert stall_res["passed"] is False, f"650ms stall should fail: {stall_res}"
    assert any(f.get("code") == "hesitation_stall" for f in stall_res.get("structured_flags", [])), (
        f"Expected structured hesitation_stall: {stall_res}"
    )
    return {
        "native_passed": native_res["passed"],
        "stall_flags": stall_res["flags"],
        "stall_codes": [f["code"] for f in stall_res["structured_flags"]],
        "stall_dtw": stall_res["rhythm_dtw"],
        "coach_cadence_codes": [c["code"] for c in coach["cadence_items"]],
    }


def check_layout_metrics(page, label: str) -> dict:
    m = page.evaluate("""() => {
        const doc = document.documentElement;
        const topbar = document.querySelector('.topbar');
        const footer = document.querySelector('.telemetry-bar');
        const rail = document.querySelector('.stage-rail');
        const waveform = document.querySelector('.waveform-strip');
        const clipBadge = waveform.querySelector('.clip-badge');
        return {
            vw: window.innerWidth,
            docOverflow: doc.scrollWidth - doc.clientWidth,
            topbarHeight: Math.round(topbar.getBoundingClientRect().height),
            topbarOverflow: topbar.scrollWidth - topbar.clientWidth,
            waveformOverflow: waveform.scrollWidth - waveform.clientWidth,
            footerHeight: Math.round(footer.getBoundingClientRect().height),
            footerOverflow: footer.scrollWidth - footer.clientWidth,
            railWidth: Math.round(rail.getBoundingClientRect().width),
            clipBadgeWidth: Math.round(clipBadge.getBoundingClientRect().width),
        };
    }""")
    assert m["docOverflow"] <= 0, f"[{label}] Horizontal doc overflow: {m}"
    assert m["topbarOverflow"] <= 0, f"[{label}] Topbar overflow: {m}"
    assert m["waveformOverflow"] <= 0, f"[{label}] Waveform strip overflow: {m}"
    assert m["footerOverflow"] <= 0, f"[{label}] Footer overflow: {m}"
    assert m["topbarHeight"] == 64, f"[{label}] Expected 64px topbar: {m}"
    assert m["footerHeight"] == 40, f"[{label}] Expected 40px footer: {m}"
    return m


def write_synthetic_wav(path: Path, duration_ms: int, pitch_hz: float, sample_rate: int = SAMPLE_RATE) -> None:
    total_frames = max(1, int(sample_rate * duration_ms / 1000))
    pcm = bytearray()
    tau = 2.0 * math.pi
    for i in range(total_frames):
        t = i / sample_rate
        pitch = pitch_hz * (1.0 + 0.10 * math.sin(tau * 0.35 * t))
        carrier = (
            0.55 * math.sin(tau * pitch * t)
            + 0.25 * math.sin(tau * 2.0 * pitch * t + 0.4)
            + 0.12 * math.sin(tau * 3.0 * pitch * t + 1.1)
        )
        # Explicit slow + fast amplitude variation with no long silence inside any segment.
        amp = (
            0.42
            + 0.20 * math.sin(tau * 0.8 * t)
            + 0.08 * math.sin(tau * 2.3 * t + 0.7)
        )
        amp *= 0.72 + 0.28 * abs(math.sin(tau * 1.35 * t))
        sample = max(-1.0, min(1.0, amp * carrier))
        pcm.extend(struct.pack("<h", int(round(sample * 32767.0))))
    with wave.open(str(path), "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(sample_rate)
        wf.writeframes(bytes(pcm))


def create_fictional_clip(clips_root: Path, fixture: dict) -> None:
    clip_dir = clips_root / fixture["id"]
    clip_dir.mkdir(parents=True, exist_ok=True)
    write_synthetic_wav(clip_dir / "audio.wav", fixture["duration_ms"], fixture["pitch_hz"])
    detail = {key: value for key, value in fixture.items() if key != "pitch_hz"}
    (clip_dir / "segments.json").write_text(json.dumps(detail, indent=2), encoding="utf-8")
    (clip_dir / "blindspots.md").write_text(
        f"# Blind Spots — {fixture['title']}\n", encoding="utf-8"
    )


def write_mock_import_worker(dest_path: Path, sample_wav: Path) -> None:
    script = f'''#!/usr/bin/env python3
import argparse, json, os, shutil, sys, time, wave
from pathlib import Path

SAMPLE_WAV = Path({str(sample_wav)!r})

def cmd_probe(url: str) -> None:
    print(json.dumps({{
        "video_id": "fictclip001",
        "title": "Studio Session: Calm Teams and Clear Habits",
        "channel": "Northlight Studio",
        "duration_sec": 5561,
        "default_start_sec": 0,
        "default_end_sec": 5561,
        "suggested_clip_id": "yt-full-66696374636c6970303031",
        "chapters": [
            {{"title": "Opening: Calm teams as a working phrase", "start_sec": 0, "end_sec": 174}},
            {{"title": "Panel: Why small teams ship faster", "start_sec": 2365, "end_sec": 2859}},
            {{"title": "Questions from the studio audience", "start_sec": 5096, "end_sec": 5271}},
        ],
    }}))

def cmd_import(args) -> None:
    stages = [
        ("downloading", 20), ("model", 36), ("model", 49),
        ("transcribing", 55), ("segmenting", 82), ("writing", 95),
    ]
    for stage, pct in stages:
        sys.stderr.write("PROGRESS:" + json.dumps({{"stage": stage, "progress_pct": pct}}) + "\\n")
        sys.stderr.flush()
        # Hold the first attempt for the UI checks, then let the retry finish.
        gate = Path(__file__).with_name(f"model-{{pct}}.continue")
        if stage == "model" and not gate.exists():
            deadline = time.monotonic() + 15
            while not gate.exists():
                if time.monotonic() > deadline:
                    sys.exit("Timed out waiting for browser")
                time.sleep(0.05)
            if pct == 49:
                sys.exit("Connection timed out")
        time.sleep(0.25)

    clips_dir = Path(args.clips_dir)
    target = clips_dir / args.clip_id
    target.mkdir(parents=True, exist_ok=True)
    # Write a valid 6-second 16kHz mono wav sliced from synthesized fictional fixture audio
    with wave.open(str(SAMPLE_WAV), "rb") as src:
        params = src.getparams()
        frames = src.readframes(min(src.getnframes(), params.framerate * 6))
    with wave.open(str(target / "audio.wav"), "wb") as dst:
        dst.setparams(params)
        dst.writeframes(frames)

    dur_ms = 6000
    if args.keep_video:
        (target / "video.mp4").write_bytes(b"synthetic video")
    detail = {{
        "youtube": {{
            "video_id": args.video_id, "title": "Studio Session", "channel": "Northlight Studio",
            "url": args.url, "duration_sec": 6, "has_video": args.keep_video,
        }},
        "words": [{{"text": "Calm", "start_ms": 200, "end_ms": 410}}],
        "id": args.clip_id,
        "title": args.title,
        "source": "YouTube · Northlight Studio",
        "kind": args.kind,
        "duration_ms": dur_ms,
        "proper_nouns": ["Northlight", "Calm", "Harbor"],
        "segments": [
            {{
                "id": 1,
                "original_start_ms": 200,
                "original_end_ms": 2800,
                "padded_start_ms": 100,
                "padded_end_ms": 2950,
                "text": "Calm teams usually share one clear goal before the workshop begins.",
            }},
            {{
                "id": 2,
                "original_start_ms": 3100,
                "original_end_ms": 5700,
                "padded_start_ms": 2950,
                "padded_end_ms": 5850,
                "text": "Good habits make difficult reviews feel much easier to handle.",
            }},
        ],
    }}
    (target / "segments.json").write_text(json.dumps(detail, indent=2), encoding="utf-8")
    (target / "blindspots.md").write_text(f"# Blind Spots — {{args.title}}\\n", encoding="utf-8")
    print(json.dumps({{
        "id": args.clip_id,
        "title": args.title,
        "source": detail["source"],
        "youtube": detail["youtube"],
        "kind": args.kind,
        "duration_ms": dur_ms,
        "segment_count": 2,
        "blindspot_count": 0,
    }}))

def main() -> None:
    p = argparse.ArgumentParser()
    sub = p.add_subparsers(dest="cmd", required=True)
    pr = sub.add_parser("probe")
    pr.add_argument("--url", required=True)
    im = sub.add_parser("import")
    im.add_argument("--url", required=True)
    im.add_argument("--video-id", required=True)
    im.add_argument("--keep-video", action="store_true")
    im.add_argument("--clip-id", required=True)
    im.add_argument("--title", required=True)
    im.add_argument("--clips-dir", required=True)
    im.add_argument("--kind", default="podcast")
    args = p.parse_args()
    if args.cmd == "probe":
        cmd_probe(args.url)
    else:
        cmd_import(args)

if __name__ == "__main__":
    main()
'''
    dest_path.write_text(script, encoding="utf-8")
    os.chmod(dest_path, 0o755)


def verify_youtube_errors(browser, base_url: str) -> None:
    # Keep intentional HTTP failures separate from the main page's error checks.
    page = browser.new_page(viewport={"width": 1024, "height": 700})
    page.goto(base_url, wait_until="networkidle")
    page.get_by_test_id("toggle-import-btn").click()
    probe = page.get_by_test_id("yt-probe-btn")
    error = page.get_by_test_id("yt-import-error")
    submit = page.get_by_test_id("yt-import-submit-btn")
    toggle = page.get_by_test_id("locale-toggle")
    url = page.get_by_test_id("yt-url-input")
    link = "https://youtu.be/fictclip002"
    url.fill(link)
    raw = "stderr: /tmp/mock-worker https://example.invalid/" + "x" * 200
    page.route("**/api/import/probe", lambda r: r.fulfill(
        status=502, json={"error": raw, "error_code": "forbidden"}), times=1)
    probe.click()
    expect(error).to_have_text("视频解析失败。YouTube 限制了访问。请稍后重试或换一个公开视频。")
    expect(url).to_have_value(link)
    expect(probe).to_be_enabled()
    expect(submit).to_have_count(0)
    toggle.click()
    expect(error).to_have_text("Could not load the video details. YouTube restricted access. Try again later or choose a public video.")
    toggle.click()

    page.route("**/api/import/probe", lambda r: r.fulfill(
        status=409, json={"error": "video in Trash"}), times=1)
    probe.click()
    expect(error).to_contain_text("回收站")
    expect(submit).to_have_count(0)

    page.route("**/api/import/probe", lambda r: r.fulfill(
        json={"video_id": "fictclip002", "title": "Demo", "duration_sec": 90}), times=1)
    probe.click()
    page.route("**/api/import/clip", lambda r: r.fulfill(
        json={"status": "error", "error": raw, "error_code": "network"}), times=1)
    submit.click()
    expect(error).to_have_text("导入失败，已保留本次输入。连接中断。请检查网络后重试。")
    expect(submit).to_have_text("重试导入")
    toggle.click()
    expect(error).to_have_text("Import failed. Your import settings are unchanged. Connection lost. Check your network and try again.")
    page.route("**/api/import/clip", lambda r: r.fulfill(
        status=503, json={"error": raw, "error_code": "service"}), times=1)
    submit.click()
    expect(error).to_have_text("Import failed. Your import settings are unchanged. Service temporarily unavailable. Try again later.")
    toggle.click()
    expect(error).to_have_text("导入失败，已保留本次输入。服务暂时不可用。请稍后重试。")
    toggle.click()
    page.route("**/api/import/clip", lambda r: r.fulfill(
        status=503, json={"error": raw, "error_code": raw}), times=1)
    submit.click()
    expect(error).to_have_text("Import failed. Your import settings are unchanged. Try again later or choose another video.")
    expect(submit).to_be_enabled()
    expect(url).to_have_value(link)
    page.close()


def verify_changed_youtube_url(page) -> None:
    url = page.get_by_test_id("yt-url-input")
    probe = page.get_by_test_id("yt-probe-btn")
    submit = page.get_by_test_id("yt-import-submit-btn")
    error = page.get_by_test_id("yt-import-error")
    original = "https://www.youtube.com/watch?v=fictclip002"
    replacement = "https://www.youtube.com/watch?v=fictclip001"
    metadata = {"video_id": "fictclip002", "title": "Old video", "duration_sec": 90}

    page.route("**/api/import/probe", lambda route: route.fulfill(json=metadata), times=2)
    page.route(
        "**/api/import/clip",
        lambda route: route.fulfill(json={"status": "error", "error": "Simulated failure"}),
        times=1,
    )
    url.fill(original)
    probe.click()
    submit.click()
    expect(error).to_have_text("导入失败，已保留本次输入。请稍后重试或换一个视频。")
    expect(submit).to_have_text("重试导入")
    url.fill(replacement)
    expect(url).to_be_focused()
    expect(submit).to_have_count(0)
    expect(error).to_have_count(0)
    expect(page.get_by_test_id("yt-probe-result")).to_have_count(0)
    page.screenshot(path=SHOT_DIR / "09-zh-changed-url-1280.png")

    # Submission must also check the displayed value if no input event fired.
    url.fill(original)
    probe.click()
    expect(submit).to_be_enabled()
    url.evaluate("(input, value) => { input.value = value; }", replacement)
    submit.click()
    expect(submit).to_have_count(0)
    expect(url).to_have_value(replacement)

    # Replace the URL while the old probe is still in flight.
    def delayed_probe(route):
        url.fill(replacement)
        route.fulfill(json=metadata)

    url.fill(original)
    page.route("**/api/import/probe", delayed_probe, times=1)
    with page.expect_response("**/api/import/probe") as late:
        probe.click()
    late.value.finished()
    expect(url).to_have_value(replacement)
    expect(probe).to_be_enabled()
    expect(page.get_by_test_id("yt-probe-result")).to_have_count(0)


def verify_model_download(page, tmp_dir: Path) -> None:
    submit = page.get_by_test_id("yt-import-submit-btn")
    progress = page.get_by_test_id("yt-import-progress")
    stage = page.locator("#yt-import-stage-label")
    pct = page.locator("#yt-import-pct-label")
    error = page.get_by_test_id("yt-import-error")
    toggle = page.get_by_test_id("locale-toggle")

    def check_progress(percent: int, screenshot: str) -> None:
        expect(pct).to_have_text(f"{percent}%")
        expect(submit).to_be_disabled()
        expect(progress).to_be_in_viewport(ratio=1)
        # Wait for the width transition and verify the rendered bar, including after a locale switch.
        page.wait_for_function("""percent => {
            const fill = document.getElementById('yt-import-progress-fill');
            return Math.abs(fill.offsetWidth - fill.parentElement.clientWidth * percent / 100) <= 1;
        }""", arg=percent, timeout=2000)
        page.screenshot(path=SHOT_DIR / screenshot)
        (tmp_dir / f"model-{percent}.continue").touch()

    page.get_by_test_id("yt-title-input").fill("A quiet conversation")
    page.get_by_test_id("yt-kind-select").select_option("interview")
    fields = ["yt-url-input", "yt-title-input", "yt-kind-select"]
    page.get_by_test_id("yt-keep-video").check()
    values = {name: page.get_by_test_id(name).input_value() for name in fields}

    with page.expect_request("**/api/import/clip") as first:
        submit.click()
    assert first.value.post_data_json["url"] == "https://www.youtube.com/watch?v=fictclip001"
    assert first.value.post_data_json["video_id"] == "fictclip001"
    assert first.value.post_data_json["keep_video"] is True
    assert {"start_sec", "end_sec", "clip_id"}.isdisjoint(first.value.post_data_json)
    expect(stage).to_contain_text("First import")
    expect(stage).to_contain_text("caching the speech model locally")
    check_progress(36, "11-en-model-36-1024.png")

    expect(pct).to_have_text("49%")
    expect(stage).to_contain_text("speech model")
    page.set_viewport_size({"width": 1280, "height": 800})
    toggle.click()
    expect(stage).to_contain_text("首次导入")
    expect(stage).to_contain_text("语音模型并缓存到本机")
    check_progress(49, "12-zh-model-49-1280.png")

    expect(error).to_contain_text("等待超时。请稍后重试。")
    expect(error).not_to_contain_text("Connection timed out")
    expect(error).to_contain_text("已保留本次输入")
    expect(error).to_be_in_viewport(ratio=1)
    expect(progress).to_have_count(0)
    expect(page.get_by_test_id("status-message")).not_to_contain_text("Connection timed out")
    expect(submit).to_have_text("重试导入")
    expect(submit).to_be_enabled()
    expect(submit).to_be_in_viewport(ratio=1)
    page.screenshot(path=SHOT_DIR / "13-zh-retry-1280.png")
    page.set_viewport_size({"width": 1024, "height": 700})
    toggle.click()
    expect(error).to_contain_text("Your import settings are unchanged")
    expect(error).to_contain_text("The request timed out. Try again later.")
    expect(error).not_to_contain_text("Connection timed out")
    expect(page.get_by_test_id("yt-keep-video")).to_be_checked()
    expect(error).to_be_in_viewport(ratio=1)
    expect(submit).to_have_text("Retry Import")
    expect(submit).to_be_in_viewport(ratio=1)
    for name, value in values.items():
        expect(page.get_by_test_id(name)).to_have_value(value)
    page.screenshot(path=SHOT_DIR / "14-en-retry-1024.png")

    with page.expect_request("**/api/import/clip") as retry:
        submit.click()
    initial = first.value.post_data_json
    repeated = retry.value.post_data_json
    # A confirmed failure can be retried with the same settings as a new operation.
    assert repeated.pop("operation_id") != initial.pop("operation_id")
    assert repeated == initial
    expect(error).to_have_count(0)


def clear_study_session(page) -> None:
    page.evaluate("""() => {
        for (const key of Object.keys(localStorage)) {
            if (key.startsWith('mora.study.')) localStorage.removeItem(key);
        }
    }""")


def verify_library_switch(browser, base_url):
    # The same host address can serve a different directory after a restart.
    page = browser.new_page()
    try:
        first, second = (clip["id"] for clip in CLIP_FIXTURES)
        index = base_url + "/api/clips"
        previous = page.request.get(index).json()
        previous["library_key"] = "old-library"
        previous["clips"][1]["title"] = "Old library only"
        detail = page.request.get(index + "/" + first).json()
        detail["library_key"] = previous["library_key"]
        page.route(index, lambda route: route.fulfill(json=previous), times=1)
        page.route(index + "/" + first, lambda route: route.fulfill(json=detail), times=1)
        page.goto(base_url, wait_until="networkidle")
        neighbor = page.get_by_test_id("clip-item-" + second)
        expect(neighbor).to_contain_text("Old library only")
        # The old page must not modify a new library that reuses clip IDs.
        with page.expect_response("**/api/trash/" + second) as moved:
            page.get_by_test_id("trash-" + second).click()
        assert moved.value.status == 409
        page.keyboard.press("Control+3")
        with page.expect_response("**/segments/1/notes") as saved:
            page.get_by_test_id("save-note-btn").click()
        assert saved.value.status == 409
        page.keyboard.press("Control+1")
        page.get_by_test_id("favorite-" + second).click()
        pending = []
        page.route(index, pending.append, times=1)
        with page.expect_request(index):
            neighbor.click()
        expect(page.get_by_test_id("favorite-" + second)).to_have_count(0)
        expect(page.get_by_test_id("start-blind-btn")).to_have_count(0)
        pending[0].continue_()
        expect(neighbor).to_contain_text(CLIP_FIXTURES[1]["title"])
        expect(page.locator("#topbar-clip-title")).to_have_text(CLIP_FIXTURES[0]["title"])
        expect(page.get_by_test_id("favorite-" + second)).to_have_attribute("aria-pressed", "false")
        old_star = "mora.study.v1.old-library.favorite." + second
        assert page.evaluate("key => localStorage.getItem(key)", old_star) == "true"

        # If the next restart interrupts the refresh, leave the old rows inaccessible.
        page.route(index + "/" + first, lambda route: route.fulfill(json=detail), times=1)
        page.route(index, lambda route: route.fulfill(status=503, json={}), times=1)
        page.get_by_test_id("clip-item-" + first).click()
        expect(page.locator("#topbar-clip-title")).to_have_text("本地服务未连接")
        expect(neighbor).to_have_count(0)
        expect(page.get_by_test_id("start-blind-btn")).to_be_disabled()
    finally:
        page.close()


def verify_library(page, tmp_clips):
    first, second = (clip["id"] for clip in CLIP_FIXTURES)
    file = tmp_clips / first / "segments.json"
    remote = "https://example.invalid/remote.jpg"
    requests = []
    def block_remote(route):
        requests.append(route.request.url)
        route.abort()

    page.route(remote, block_remote)
    # Apply the desktop policy to this real library page, including local images.
    desktop = (ROOT / "src-tauri/src/main.rs").read_text(encoding="utf-8")
    csp = desktop.split('const CSP: &str = "', 1)[1].split('"', 1)[0]

    def desktop_headers(route):
        response = route.fetch()
        route.fulfill(response=response, headers={**response.headers, "content-security-policy": csp})

    entry = page.url
    page.route(entry, desktop_headers)
    thumbnail = base64.b64encode((UI_DIR / "assets/favicon-32.png").read_bytes()).decode()

    # Exercise the real store -> /api/clips -> library, including a remote-only image.
    originals = {}
    for clip_id in (first, second):
        descriptor = tmp_clips / clip_id / "segments.json"
        originals[descriptor] = descriptor.read_bytes()
        clip = json.loads(originals[descriptor])
        clip["youtube"] = {
            "video_id": "fictclip001" if clip_id == first else "fictclip002",
            "title": clip["title"],
            "duration_sec": 14, "channel": "City Radio" if clip_id == first else "",
            "thumbnail": remote, "thumbnail_data": "data:image/png;base64," + thumbnail if clip_id == first else remote,
            "has_video": False,
        }
        clip["youtube"]["url"] = "https://youtu.be/" + clip["youtube"]["video_id"]
        if clip_id == second:
            clip["transcription"] = {"batch_ms": 4000, "completed": [0]}
            clip["transcript_complete"] = False
            clip["segments"] = clip["segments"][:1]
        descriptor.write_text(json.dumps(clip), encoding="utf-8")
    before = file.read_bytes()
    page.reload(wait_until="networkidle")
    row = page.get_by_test_id("clip-item-" + first)
    neighbor = page.get_by_test_id("clip-item-" + second)
    search = page.get_by_test_id("library-search")
    favorites = page.locator("#favorites-only")
    star = page.get_by_test_id("favorite-" + first)
    resume = page.get_by_test_id("resume-" + first)
    expect(row).to_contain_text("City Radio · 0:13")
    expect(row.locator("img")).to_have_js_property("naturalWidth", 32)
    expect(neighbor.locator("img")).to_have_count(0)
    search.fill("city radio")
    expect(neighbor).to_have_count(0)
    favorites.click()
    expect(row).to_have_count(0)
    expect(page.get_by_test_id("start-blind-btn")).to_be_disabled()
    favorites.click()
    search.fill("")
    star.press("Enter")
    favorites.click()
    expect(row).to_be_visible()
    expect(neighbor).to_have_count(0)
    page.locator("#details-" + first).click()
    title = page.get_by_test_id("title-" + first)
    title.fill("  ")
    title.press("Enter")
    expect(title).to_be_visible()
    title.fill("  Morning <practice>  ")
    title.press("Enter")
    expect(page.locator("#topbar-clip-title")).to_have_text("Morning <practice>")
    expect(row).to_contain_text("Morning <practice>")
    favorites.click()
    resume.click()
    expect(page.get_by_test_id("dictation-input")).to_be_visible()
    page.keyboard.press("Alt+ArrowRight")
    page.get_by_test_id("dictation-input").fill("library draft")
    page.keyboard.press("Control+1")
    expect(row).to_contain_text("00:02.8")
    expect(row).to_contain_text("上次学习")
    # A background worker finishes while another video is open.
    expect(neighbor).to_contain_text("整片转写 50%")
    snapshot = tmp_clips / second / "segments.json"
    completed = json.loads(snapshot.read_text())
    completed["transcription"]["completed"].append(1)
    completed["transcript_complete"] = True
    completed["segments"] = CLIP_FIXTURES[1]["segments"]
    snapshot.write_text(json.dumps(completed), encoding="utf-8")
    neighbor.click()
    expect(neighbor).to_have_attribute("aria-current", "true")
    expect(neighbor).to_contain_text("整片转写 100%")
    page.reload(wait_until="networkidle")
    expect(star).to_have_attribute("aria-pressed", "true")
    expect(row).to_contain_text("Morning <practice>")
    page.screenshot(path=SHOT_DIR / "library-zh.png")
    page.set_viewport_size({"width": 1024, "height": 700})
    page.get_by_test_id("locale-toggle").click()
    page.locator("#details-" + first).click()
    expect(page.locator("#info-" + first)).to_contain_text(CLIP_FIXTURES[0]["title"])
    expect(resume).to_have_text("Resume")
    assert page.locator("#stage-viewport").evaluate("el => el.scrollWidth <= el.clientWidth")
    page.screenshot(path=SHOT_DIR / "library-details-en.png")
    page.get_by_test_id("locale-toggle").click()
    page.set_viewport_size({"width": 1280, "height": 800})
    page.get_by_test_id("trash-" + first).click()
    expect(row).to_have_count(0)
    page.get_by_test_id("toggle-trash").click()
    expect(page.get_by_test_id("trash-list")).to_contain_text("Morning <practice>")
    page.get_by_test_id("restore-" + first).click()
    expect(star).to_have_attribute("aria-pressed", "true")
    expect(row).to_have_attribute("aria-current", "true")
    assert file.read_bytes() == before

    # Restoring a clip should not replace a newer selection made while the
    # refreshed index is still in flight.
    page.get_by_test_id("trash-" + second).click()
    restore = page.get_by_test_id("restore-" + second)
    expect(restore).to_be_visible()
    pending = []
    page.route("**/api/clips", pending.append, times=1)
    with page.expect_request("**/api/clips"):
        restore.click()
    with page.expect_response("**/api/clips/" + first):
        row.click()
    # Hold the actual response while a newer progress row is published.
    held = pending.pop()
    snapshot = held.fetch()
    page.keyboard.press("Control+2")
    check = page.get_by_test_id("segment-complete")
    check.check()
    expect(page.get_by_test_id("stage-count")).to_have_text("1/4 · 25%")
    with page.expect_response("**/api/clips"):
        page.keyboard.press("Control+1")
    expect(row).to_contain_text("盲听 1/4 · 25%")
    held.fulfill(response=snapshot)
    expect(neighbor).to_be_visible()
    expect(row).to_have_attribute("aria-current", "true")
    expect(row).to_contain_text("盲听 1/4 · 25%")
    resume.click()
    check.uncheck()
    expect(page.get_by_test_id("stage-count")).to_have_text("0/4 · 0%")
    expect(page.get_by_test_id("segment-counter")).to_have_text("02/04")
    expect(page.get_by_test_id("dictation-input")).to_have_value("library draft")
    assert SEG2_TEXT not in page.locator("#stage-viewport").inner_text()
    page.keyboard.press("Control+4")
    page.keyboard.press("Control+1")
    resume.click()
    expect(page.get_by_test_id("stage-view-4")).to_be_visible()
    assert SEG2_TEXT not in page.locator("#stage-viewport").inner_text()
    assert not requests
    for descriptor, contents in originals.items():
        descriptor.write_bytes(contents)
    page.unroute(remote)
    page.unroute(entry, desktop_headers)
    clear_study_session(page)


def verify_draft_after_list_failure(browser, base_url: str) -> None:
    # Start with no cached library identity. Both the startup and post-import lists fail.
    page = browser.new_page()
    try:
        imported = CLIP_FIXTURES[1]
        metadata = {"video_id": "fictclip004", "title": imported["title"], "duration_sec": 90}
        # Keep interception active after the last one-shot route. Chromium
        # can stall the immediate detail fetch during Fetch.disable.
        page.route("**/api/clips/*", lambda route: route.continue_())
        page.route("**/api/clips", lambda route: route.fulfill(status=503, json={"error": "unavailable"}), times=2)
        page.route("**/api/import/probe", lambda route: route.fulfill(json=metadata), times=1)
        page.route("**/api/import/clip", lambda route: route.fulfill(json={"status": "done", "clip": imported}), times=1)
        page.goto(base_url, wait_until="networkidle")
        page.get_by_test_id("toggle-import-btn").click()
        page.get_by_test_id("yt-url-input").fill("https://www.youtube.com/watch?v=fictclip004")
        page.get_by_test_id("yt-probe-btn").click()
        with page.expect_response("**/api/clips") as refresh:
            page.get_by_test_id("yt-import-submit-btn").click()
        assert refresh.value.status == 503
        expect(page.locator("#topbar-clip-title")).to_have_text(imported["title"])
        page.get_by_test_id("start-blind-btn").click()
        draft = page.get_by_test_id("dictation-input")
        draft.fill("check my draft")
        page.reload(wait_until="networkidle")
        expect(page.locator("#topbar-clip-title")).to_have_text(imported["title"])
        expect(draft).to_have_value("check my draft")
    finally:
        page.close()


def verify_grade_order(browser, base_url):
    page = browser.new_page()
    try:
        page.goto(base_url, wait_until="networkidle")
        page.keyboard.press("Control+2")
        field = page.get_by_test_id("dictation-input")
        verdict = page.get_by_test_id("diff-verdict")
        pending = []
        page.route("**/grade", pending.append, times=1)
        answer = CLIP_FIXTURES[0]["segments"][0]["text"]
        field.fill(answer.replace(" for ", " "))
        with page.expect_request("**/grade"):
            field.press("Enter")
        earlier = pending[0].fetch()
        assert earlier.ok and not earlier.json()["report"]["passed"]
        field.fill(answer)
        field.press("Enter")
        expect(verdict).to_contain_text("100%")
        with page.expect_event("requestfinished", predicate=lambda req: req.url.endswith("/grade")):
            pending[0].fulfill(response=earlier)
        page.evaluate("new Promise(resolve => requestAnimationFrame(resolve))")
        expect(verdict).to_contain_text("100%")
        field.press("Enter")
        expect(field).to_have_value("")
    finally:
        page.close()


def verify_progress(browser, base_url: str) -> None:
    page = browser.new_page(viewport={"width": 1024, "height": 768})
    try:
        page.goto(base_url, wait_until="networkidle")
        check = page.get_by_test_id("segment-complete")
        count = page.get_by_test_id("stage-count")
        expect(check).to_be_hidden()
        for stage in (2, 3, 4):
            page.keyboard.press(f"Control+{stage}")
            expect(check).not_to_be_checked()
            expect(count).to_have_text("0/4 · 0%")
            check.check()
            expect(count).to_have_text("1/4 · 25%")
        page.screenshot(path=SHOT_DIR / "progress-recite.png")

        page.reload(wait_until="networkidle")
        expect(check).to_be_checked()
        page.get_by_test_id("locale-toggle").click()
        expect(page.get_by_text("Segment complete", exact=True)).to_be_visible()
        page.get_by_test_id("next-seg-btn").click()
        expect(check).not_to_be_checked()
        expect(count).to_have_text("1/4 · 25%")
        page.get_by_test_id("prev-seg-btn").click()
        expect(check).to_be_checked()
        page.keyboard.press("Control+1")
        row = page.get_by_test_id("clip-item-" + CLIP_FIXTURES[0]["id"])
        expect(row.locator(".clip-progress")).to_have_text(
            "Blind 1/4 · 25% Deep 1/4 · 25% Recite 1/4 · 25%"
        )
        page.screenshot(path=SHOT_DIR / "progress-library.png")

        # A failed write must leave the confirmed state intact.
        page.keyboard.press("Control+2")
        page.route("**/progress", lambda r: r.fulfill(status=503), times=1)
        check.click()
        expect(page.get_by_test_id("status-message")).to_contain_text("Couldn’t save progress")
        for stage in (2, 3, 4):
            page.keyboard.press(f"Control+{stage}")
            expect(check).to_be_checked()
            check.uncheck()
            expect(count).to_have_text("0/4 · 0%")
        page.keyboard.press("Control+1")
        expect(row.locator(".clip-progress")).to_have_text(
            "Blind 0/4 · 0% Deep 0/4 · 0% Recite 0/4 · 0%"
        )
    finally:
        page.close()


def verify_slice_during_import(page, base_url: str) -> None:
    original, imported = CLIP_FIXTURES
    metadata = {"video_id": "fictclip004", "title": imported["title"], "duration_sec": 90}
    start = page.get_by_test_id("slice-start-select")
    end = page.get_by_test_id("slice-end-select")
    title = page.get_by_test_id("slice-title-input")
    # Keep interception active as the real clip detail starts loading.
    # Removing the final one-shot route mid-fetch can stall that request.
    index = base_url + "/api/clips"
    library = page.request.get(index).json()["library_key"]
    def list_clips(route):
        route.fulfill(json={"clips": clips, "library_key": library})
    page.route(index, list_clips)

    # Each edit must cancel auto-selection on its own. Use real, loadable clip
    # details so a mistaken switch cannot be masked by a failed clip request.
    # Keep Fetch enabled between fixtures, including after the list mock.
    def detail_passthrough(route):
        route.continue_()
    page.route("**/api/clips/*", detail_passthrough)
    for edit in ("start", "end", "title", "late-title", "empty", "stale-list", "bad-detail"):
        clear_study_session(page)
        clips = [] if edit == "empty" else [original]
        page.goto(base_url)
        page.get_by_test_id("toggle-import-btn").click()
        page.route("**/api/import/probe", lambda route: route.fulfill(json=metadata), times=1)
        pending = []
        page.route("**/api/import/clip", pending.append, times=1)
        page.get_by_test_id("yt-url-input").fill("https://www.youtube.com/watch?v=fictclip004")
        page.get_by_test_id("yt-probe-btn").click()
        with page.expect_request("**/api/import/clip"):
            page.get_by_test_id("yt-import-submit-btn").click()

        if edit == "start":
            start.select_option("2")
        elif edit == "end":
            end.select_option("3")
        elif edit == "title":
            title.fill("My practice draft")
        elif edit == "empty":
            expect(page.get_by_test_id("start-blind-btn")).to_be_disabled()

        if edit != "stale-list":
            clips.append(imported)
        if edit == "bad-detail":
            page.route(f"**/api/clips/{imported['id']}", lambda route: route.fulfill(
                json={}), times=1)
        done = {"status": "done", "clip": imported}
        if edit == "late-title":
            # Hold the real detail request after the list refresh, then edit the original slice.
            detail = []
            detail_url = f"**/api/clips/{imported['id']}"
            page.route(detail_url, detail.append, times=1)
            page.route("**/api/import/jobs/slice", lambda route: route.fulfill(json=done), times=1)
            with page.expect_request(detail_url):
                pending[0].fulfill(json={"status": "running", "job_id": "slice", "progress_pct": 80})
                expect(page.get_by_test_id("yt-import-progress")).to_be_visible()
            expect(page.get_by_test_id("slice-submit-btn")).to_be_disabled()
            title.fill("My practice draft")
            expect(page.get_by_test_id("slice-submit-btn")).to_be_enabled()
            title.evaluate("input => input.setSelectionRange(3, 11)")
            detail[0].continue_()
        else:
            pending[0].fulfill(json=done)
        expect(page.locator("#status-message")).to_contain_text(imported["title"])
        expect(page.get_by_test_id("yt-import-progress")).to_have_count(0)
        expect(page.get_by_test_id(f"clip-item-{imported['id']}")).to_be_visible()
        if edit == "bad-detail":
            expect(page.locator("#status-message")).to_contain_text("打开失败")
            expect(page.locator("#topbar-clip-title")).to_have_text(original["title"])
            page.get_by_test_id(f"clip-item-{imported['id']}").click()
            expect(page.locator("#topbar-clip-title")).to_have_text(imported["title"])
        elif edit == "stale-list":
            expect(page.locator("#status-message")).to_contain_text("列表可能不完整")
            expect(page.get_by_test_id(f"clip-item-{original['id']}")).to_be_visible()
            expect(page.locator("#topbar-clip-title")).to_have_text(imported["title"])
        elif edit == "empty":
            expect(page.locator("#topbar-clip-title")).to_have_text(imported["title"])
            page.get_by_test_id("start-blind-btn").click()
            expect(page.get_by_test_id("dictation-input")).to_be_visible()
            # Keep this exercise independent of the next case's restored stage.
            page.keyboard.press("Control+1")
            expect(page.get_by_test_id("toggle-import-btn")).to_be_visible()
        else:
            expect(page.locator("#topbar-clip-title")).to_have_text(original["title"])
            expect(start).to_have_value("2" if edit == "start" else "1")
            expect(end).to_have_value("3" if edit == "end" else "4")
            expect(title).to_have_value("My practice draft" if edit in ("title", "late-title") else "")
            if edit == "late-title":
                expect(title).to_be_focused()
                assert title.evaluate("input => [input.selectionStart, input.selectionEnd]") == [3, 11]
    page.unroute(index, list_clips)

    page.unroute("**/api/clips/*", detail_passthrough)

def verify_microphone(page, base_url: str) -> None:
    page.goto(base_url, wait_until="networkidle")
    page.keyboard.press("Control+4")
    record = page.get_by_test_id("record-btn")
    expect(record).to_be_visible()
    # Synthetic Web Audio tracks only. Control exactly when the permission prompt settles.
    page.evaluate("""() => {
        const ctx = new AudioContext();
        const mic = window.testMic = {
            requests: [], tracks: [],
            grant(index) {
                const stream = ctx.createMediaStreamDestination().stream;
                this.tracks.push(...stream.getTracks());
                this.requests[index].resolve(stream);
            },
            deny(index) {
                this.requests[index].reject(new DOMException("Test denial", "NotAllowedError"));
            },
        };
        navigator.mediaDevices.getUserMedia = () => new Promise((resolve, reject) => {
            mic.requests.push({resolve, reject});
        });
        const addModule = AudioWorklet.prototype.addModule;
        AudioWorklet.prototype.addModule = async function(url) {
            await new Promise(resolve => { mic.load = resolve; });
            return addModule.call(this, url);
        };
    }""")

    def track_states():
        return page.evaluate("testMic.tracks.map(t => t.readyState)")

    record.click()
    page.keyboard.press("Control+2")
    expect(record).to_have_count(0)
    page.evaluate("testMic.grant(0)")
    assert track_states() == ["ended"], f"Live microphone outside recitation: {track_states()}"

    page.keyboard.press("Control+4")
    record.click()
    page.keyboard.press("Alt+ArrowRight")
    expect(page.get_by_test_id("segment-counter")).to_have_text("02/04")
    page.keyboard.press("Alt+ArrowLeft")
    expect(page.get_by_test_id("segment-counter")).to_have_text("01/04")
    page.evaluate("testMic.grant(1)")
    assert track_states() == ["ended"] * 2

    record.click()
    page.keyboard.press("Control+k")
    page.get_by_test_id("cmd-palette-input").fill(CLIP_FIXTURES[1]["title"])
    page.keyboard.press("Enter")
    expect(page.locator("#topbar-clip-title")).to_have_text(CLIP_FIXTURES[1]["title"])
    page.evaluate("testMic.grant(2)")
    assert track_states() == ["ended"] * 3

    record.evaluate("btn => { btn.click(); btn.click(); }")
    page.keyboard.press("Alt+r")
    assert page.evaluate("testMic.requests.length") == 4
    expect(record).to_be_disabled()
    page.screenshot(path=SHOT_DIR / "15-zh-mic-pending-1280.png", animations="disabled")
    page.evaluate("testMic.deny(3)")
    status = page.get_by_test_id("status-message")
    expect(status).to_contain_text("Test denial")
    expect(record).to_be_enabled()

    # Leave after permission, while the worklet module is still loading.
    record.click()
    page.evaluate("testMic.grant(4)")
    page.wait_for_function("() => !!testMic.load", timeout=3000)
    assert track_states()[-1] == "live"
    page.keyboard.press("Control+2")
    assert track_states() == ["ended"] * 4
    page.keyboard.press("Control+4")
    page.evaluate("testMic.load()")
    record.click()
    page.evaluate("testMic.grant(5)")
    expect(record).to_contain_text("停止录音")
    assert track_states() == ["ended"] * 4 + ["live"]
    page.keyboard.press("Alt+ArrowRight")
    assert track_states() == ["ended"] * 5
    expect(record).to_contain_text("录音检测")
    expect(status).not_to_contain_text("正在录制")

    # Fail after acquiring a stream. A retry must still work.
    page.evaluate("""() => {
        const proto = AudioContext.prototype;
        const create = proto.createMediaStreamSource;
        proto.createMediaStreamSource = function(stream) {
            proto.createMediaStreamSource = create;
            throw new Error("Test setup failure");
        };
    }""")
    record.click()
    page.evaluate("testMic.grant(6)")
    expect(status).to_contain_text("Test setup failure")
    assert track_states() == ["ended"] * 6

    # Out-of-order permission responses must not affect a newer recording of the same sentence.
    for _ in range(2):
        record.click()
        page.keyboard.press("Control+2")
        page.keyboard.press("Control+4")
    record.click()
    page.evaluate("testMic.grant(9)")
    expect(record).to_contain_text("停止录音")
    page.evaluate("testMic.deny(8); testMic.grant(7)")
    assert track_states() == ["ended"] * 6 + ["live", "ended"]
    expect(status).to_contain_text("正在录制")
    expect(record).to_contain_text("停止录音")
    expect(record).to_be_enabled()
    page.screenshot(path=SHOT_DIR / "16-zh-mic-active-1280.png", animations="disabled")
    record.click()
    assert track_states() == ["ended"] * 8
    expect(record).to_be_enabled()

    # Complete an import only after another clip is being recorded.
    page.keyboard.press("Control+1")
    page.get_by_test_id("toggle-import-btn").click()
    metadata = {"video_id": "fictclip003", "title": "Background clip", "duration_sec": 90}
    page.route("**/api/import/probe", lambda route: route.fulfill(json=metadata), times=1)
    pending = []
    page.route("**/api/import/clip", pending.append, times=1)
    page.get_by_test_id("yt-url-input").fill("https://www.youtube.com/watch?v=fictclip003")
    page.get_by_test_id("yt-probe-btn").click()
    with page.expect_request("**/api/import/clip"):
        page.get_by_test_id("yt-import-submit-btn").click()
    page.keyboard.press("Control+4")
    record.click()
    page.evaluate("testMic.grant(10)")
    expect(record).to_contain_text("停止录音")
    clip = {"id": "background", "title": metadata["title"]}
    page.route("**/api/clips", lambda route: route.fulfill(json={"clips": [*CLIP_FIXTURES, clip]}), times=1)
    pending[0].fulfill(json={"status": "done", "clip": clip})
    expect(status).to_contain_text("已导入“Background clip”")
    expect(status).to_contain_text(clip["title"])
    assert track_states()[-1] == "live", "Import interrupted recording"
    expect(record).to_contain_text("停止录音")
    expect(page.locator("#topbar-clip-title")).to_have_text(CLIP_FIXTURES[1]["title"])
    expect(page.get_by_test_id("segment-counter")).to_have_text("02/02")
    page.screenshot(path=SHOT_DIR / "17-zh-background-import-1280.png", animations="disabled")

    def hide_page():
        page.evaluate("""() => {
            Object.defineProperty(document, 'hidden', {value: true, configurable: true});
            document.dispatchEvent(new Event('visibilitychange'));
            delete document.hidden;
            document.dispatchEvent(new Event('visibilitychange'));
        }""")

    hide_page()
    assert track_states()[-1] == "ended", "Recording continued in background"
    expect(record).to_contain_text("录音检测")
    record.click()
    hide_page()
    page.evaluate("testMic.grant(11)")
    assert track_states()[-1] == "ended", "Late permission restarted hidden recording"
    page.keyboard.press("Control+1")
    expect(page.get_by_test_id("clip-item-background")).to_contain_text("Background clip")
    page.keyboard.press("Control+4")

    page.evaluate("""() => {
        window.AudioWorkletNode = class extends AudioWorkletNode {
            constructor(...args) {
                super(...args);
                testMic.capture = this;
            }
        };
    }""")
    record.click()
    page.evaluate("testMic.grant(12)")
    expect(record).to_contain_text("停止录音")
    page.evaluate("""() => {
        const node = testMic.capture;
        const rate = node.context.sampleRate;
        const clicks = new Float32Array(rate * 8).fill(0.001);
        for (let i = 0; i < 8; i++) {
            const offset = Math.round(rate * (i + 0.5)) - 5;
            clicks.fill(0.1, offset, offset + 10);
        }
        node.port.onmessage({data: clicks});
    }""")
    record.click()
    expect(page.get_by_test_id("mic-issue")).to_be_visible()
    expect(page.get_by_test_id("fluency-metrics")).to_have_count(0)
    record.click()
    page.evaluate("testMic.grant(13)")
    expect(record).to_contain_text("停止录音")
    with page.expect_response("**/fluency", timeout=30000) as analysis:
        page.evaluate("""() => {
            const node = testMic.capture;
            const block = new Float32Array(node.context.sampleRate * 7);
            for (let i = 0; i < block.length; i++) {
                block[i] = 0.12 * Math.sin(2 * Math.PI * 180 * i / node.context.sampleRate);
            }
            for (let i = 0; i < 35; i++) node.port.onmessage?.({data: block});
        }""")
        assert track_states()[-1] == "ended", "Sample cap did not release the microphone"
    assert analysis.value.ok
    assert analysis.value.request.headers["x-sample-rate"] == str(SAMPLE_RATE)
    assert analysis.value.request.sizes()["requestBodySize"] == 240 * SAMPLE_RATE * 4 < 16 * 1024**2
    expect(record).to_be_enabled()
    expect(page.locator("#playback-self-btn")).to_be_enabled()
    expect(page.get_by_test_id("segment-complete")).not_to_be_checked()


def verify_microphone_input(browser, base_url: str, console_errors: list[str], page_errors: list[str]) -> None:
    ctx = browser.new_context(viewport={"width": 1280, "height": 800})
    page = ctx.new_page()
    page.set_default_timeout(4500)
    page.on("console", lambda m: console_errors.append(m.text) if m.type == "error" else None)
    page.on("pageerror", lambda e: page_errors.append(str(e)))
    calls = []
    page.on("request", lambda req: calls.append(req) if req.url.endswith("/fluency") else None)
    page.add_init_script("""(() => {
        const mic = window.__mic = {
            attached: true, mismatch: false, none: false, emptyId: false,
            opens: [], tracks: [], ctx: null,
        };
        navigator.mediaDevices.enumerateDevices = async () => {
            if (mic.hold) await new Promise(resolve => mic.pending.push(resolve));
            if (mic.none) return [];
            return !sessionStorage.grant
                ? [{ kind: 'audioinput', deviceId: '', label: '' }]
                : [{ kind: 'audioinput', deviceId: 'default', label: 'Default - Virtual Cable' },
                   { kind: 'audioinput', deviceId: 'cable', label: 'Virtual Cable' },
                   ...(mic.attached ? [{ kind: 'audioinput', deviceId: 'physical', label: 'Studio USB Microphone' }] : [])];
        };
        navigator.mediaDevices.getUserMedia = async ({ audio }) => {
            const id = audio?.deviceId?.exact ?? 'cable';
            mic.opens.push(id);
            if (id === 'physical' && (!mic.attached || mic.cannotOpen)) {
                throw new DOMException('Missing', 'OverconstrainedError');
            }
            sessionStorage.grant = '1';
            const audioCtx = mic.ctx ||= new AudioContext();
            const tone = audioCtx.createOscillator(), dest = audioCtx.createMediaStreamDestination();
            if (id === 'physical') tone.connect(dest);
            tone.start();
            const actual = mic.emptyId ? '' : mic.mismatch ? 'cable' : id;
            const track = dest.stream.getAudioTracks()[0];
            track.getSettings = () => ({ deviceId: actual });
            Object.defineProperty(track, 'label', { value: actual === 'physical' ? 'Studio USB Microphone' : 'Virtual Cable' });
            mic.tracks.push(track);
            return dest.stream;
        };
    })()""")
    try:
        btn = page.get_by_test_id("record-btn")
        sel = page.get_by_test_id("mic-input")
        issue = page.get_by_test_id("mic-issue")
        metrics = page.get_by_test_id("fluency-metrics")

        page.goto(base_url, wait_until="networkidle")
        page.keyboard.press("Control+4")
        expect(btn).to_be_visible()
        assert page.evaluate("window.__mic.opens.length") == 0
        btn.click()
        page.wait_for_selector("#record-btn.btn-danger-active")
        page.wait_for_timeout(900)
        btn.click()
        expect(btn).to_be_enabled()
        assert not calls, "Silence was scored"
        expect(issue).to_be_visible()
        expect(metrics).to_have_count(0)
        expect(sel).to_be_visible()
        options = sel.locator("option").evaluate_all("els => els.map(e => [e.value, e.textContent.trim()])")
        values = [v for v, _ in options]
        assert "cable" in values and "physical" in values and "default" not in values, options
        assert any("Studio USB Microphone" in label for _, label in options), options
        assert page.evaluate("window.__mic.opens") == ["cable"]

        sel.select_option("physical")
        page.keyboard.press("Alt+r")
        page.wait_for_selector("#record-btn.btn-danger-active")
        page.wait_for_function("() => Number(document.querySelector('[data-testid=mic-level]')?.getAttribute('aria-valuenow')) > 0")
        page.wait_for_timeout(900)
        page.keyboard.press("Alt+r")
        expect(btn).to_be_enabled()
        expect(metrics).to_be_visible()
        assert len(calls) == 1 and max(map(abs, memoryview(calls[0].post_data_buffer).cast("f"))) > 0.01
        assert page.evaluate("window.__mic.opens") == ["cable", "physical"]
        assert page.evaluate("window.__mic.tracks.at(-1).readyState") == "ended"
        page.keyboard.press("Alt+m")
        page.wait_for_selector("#playback-self-btn.btn-primary")

        # Keep the last take available while a second capture awaits permission.
        # Neither the command palette nor shortcuts may bypass a disabled button.
        page.evaluate("""() => {
            const mic = window.__mic;
            mic.starts = 0;
            const start = AudioBufferSourceNode.prototype.start;
            AudioBufferSourceNode.prototype.start = function(...args) {
                mic.starts++;
                return start.apply(this, args);
            };
            const request = navigator.mediaDevices.getUserMedia;
            navigator.mediaDevices.getUserMedia = async (options) => {
                navigator.mediaDevices.getUserMedia = request;
                await new Promise(resolve => { mic.grant = resolve; });
                return request(options);
            };
        }""")
        sel.select_option("cable")
        page.keyboard.press("Alt+r")
        expect(btn).to_be_disabled()
        for phase in ("starting", "recording"):
            if phase == "recording":
                page.evaluate("window.__mic.grant()")
                page.wait_for_selector("#record-btn.btn-danger-active")
            for selector in ("#playback-self-btn", "#play-native-btn", "#play-toggle-btn", "#chorusing-toggle"):
                expect(page.locator(selector)).to_be_disabled()
            for shortcut in ("Alt+m", "Alt+c", "Control+Space", "Tab"):
                page.keyboard.press(shortcut)
            page.keyboard.press("Control+k")
            page.get_by_test_id("cmd-palette-input").fill("play self")
            page.keyboard.press("Enter")
            assert page.evaluate("window.__mic.starts") == 0, phase
        page.wait_for_timeout(900)
        page.keyboard.press("Alt+r")
        expect(btn).to_be_enabled()
        assert len(calls) == 1, "Explicit silence was scored"
        expect(metrics).to_have_count(0)
        expect(issue).to_be_visible()

        sel.select_option("physical")
        page.reload(wait_until="networkidle")
        expect(page.get_by_test_id("cue-tab-3")).to_have_attribute("aria-pressed", "true")
        expect(sel.locator('option[value="cable"]')).to_have_count(1)
        expect(sel).to_have_value("physical")
        assert page.evaluate("window.__mic.opens.length") == 0

        btn.click()
        page.wait_for_selector("#record-btn.btn-danger-active")
        page.evaluate("""() => {
            window.__mic.attached = false;
            navigator.mediaDevices.dispatchEvent(new Event('devicechange'));
        }""")
        expect(issue).to_be_visible()
        expect(sel).to_have_value("physical")
        assert page.evaluate("window.__mic.tracks.at(-1).readyState") == "ended"
        page.keyboard.press("Alt+r")
        assert page.evaluate("window.__mic.opens") == ["physical"]
        assert len(calls) == 1

        page.evaluate("""() => {
            window.__mic.attached = true;
            window.__mic.mismatch = true;
            navigator.mediaDevices.dispatchEvent(new Event('devicechange'));
        }""")
        expect(issue).to_be_hidden()
        btn.click()
        expect(issue).to_be_visible()
        assert page.evaluate("window.__mic.opens") == ["physical", "physical"]
        assert page.evaluate("window.__mic.tracks.at(-1).readyState") == "ended"
        assert len(calls) == 1

        page.evaluate("window.__mic.mismatch = false")
        btn.click()
        page.wait_for_selector("#record-btn.btn-danger-active")
        page.evaluate("window.__mic.tracks.at(-1).dispatchEvent(new Event('ended'))")
        expect(issue).to_be_visible()
        assert page.evaluate("window.__mic.tracks.at(-1).readyState") == "ended"
        assert len(calls) == 1

        btn.click()
        page.wait_for_selector("#record-btn.btn-danger-active")
        assert page.evaluate("window.__mic.tracks.at(-1).readyState") == "live"
        page.evaluate("""() => {
            window.__mic.none = true;
            window.__mic.attached = false;
            navigator.mediaDevices.dispatchEvent(new Event('devicechange'));
        }""")
        expect(issue).to_be_visible()
        expect(issue).to_contain_text("离线")
        expect(btn).to_be_enabled()
        assert page.evaluate("window.__mic.tracks.at(-1).readyState") == "ended"
        assert len(calls) == 1
        expect(metrics).to_have_count(0)

        page.evaluate("""() => {
            window.__mic.none = false;
            window.__mic.attached = true;
            window.__mic.pending = [];
            window.__mic.hold = true;
        }""")
        page.keyboard.press("Alt+r")
        page.evaluate("""async () => {
            const mic = window.__mic;
            navigator.mediaDevices.dispatchEvent(new Event('devicechange'));
            mic.hold = false;
            mic.pending[0]();
            await new Promise(resolve => setTimeout(resolve, 0));
            mic.pending[1]();
        }""")
        page.wait_for_selector("#record-btn.btn-danger-active")
        assert page.evaluate("window.__mic.opens.at(-1)") == "physical"
        assert page.evaluate("window.__mic.tracks.at(-1).readyState") == "live"
        sel.select_option("cable")
        assert page.evaluate("window.__mic.tracks.at(-1).readyState") == "ended"
        sel.select_option("physical")
        assert len(calls) == 1

        page.evaluate("window.__mic.emptyId = true")
        btn.click()
        expect(issue).to_be_visible()
        expect(btn).to_be_enabled()
        assert page.evaluate("window.__mic.opens.at(-1)") == "physical"
        assert page.evaluate("window.__mic.tracks.at(-1).readyState") == "ended"
        assert len(calls) == 1
        expect(metrics).to_have_count(0)

        page.evaluate("window.__mic.cannotOpen = true")
        btn.click()
        expect(issue).to_contain_text("中断")
        assert len(calls) == 1

        page.evaluate("""() => {
            sessionStorage.removeItem('grant');
            window.__mic.attached = false;
        }""")
        btn.click()
        expect(issue).to_contain_text("离线")
        assert page.evaluate("window.__mic.opens.at(-1)") == "physical"
        assert len(calls) == 1
    finally:
        ctx.close()


def verify_playback_speed(browser, base_url):
    page = browser.new_page()
    try:
        page.clock.install()
        page.goto(base_url, wait_until="networkidle")
        page.keyboard.press("Control+4")
        page.evaluate("""() => {
            window.starts = [];
            const decode = AudioContext.prototype.decodeAudioData;
            AudioContext.prototype.decodeAudioData = async function(raw) {
                const buffer = await decode.call(this, raw);
                window.decoded = true;
                return buffer;
            };
            const start = AudioBufferSourceNode.prototype.start;
            AudioBufferSourceNode.prototype.start = function(when, offset) {
                starts.push({duration: this.buffer.duration, offset});
                return start.call(this, when, offset);
            };
        }""")
        chorus = page.get_by_test_id("chorusing-toggle")
        pending = []
        url = "**/audio.wav?speed=1.0"
        page.route(url, pending.append, times=2)
        with page.expect_request(url):
            chorus.click()
        chorus.click()
        pending[0].fulfill(response=pending[0].fetch())
        page.wait_for_function("window.decoded")
        assert page.evaluate("starts.length") == 0, "Playback started after disabling chorusing"
        with page.expect_request(url):
            chorus.click()
        page.keyboard.press("Control+-")
        pending[1].fulfill(response=pending[1].fetch())
        page.wait_for_function("starts.length > 0")
        first = page.evaluate("starts[0]")
        assert first["duration"] > 2.8, first  # First sentence at 0.9x
        page.wait_for_function("parseFloat(document.querySelector('#waveform-time').textContent.slice(3)) >= 0.4")
        page.keyboard.press("Control+Space")
        page.keyboard.press("Control+-")
        page.keyboard.press("Control+-")
        page.keyboard.press("Control+Space")
        page.wait_for_function("starts.length >= 2")
        resumed = page.evaluate("starts[1]")
        assert resumed["offset"] >= 0.49, resumed  # 0.4s at 0.9x, resumed at 0.7x
        page.keyboard.press("Control+=")
        page.wait_for_function("starts.length >= 3")
        gap = page.locator("#chorusing-label")
        expect(gap).to_contain_text("跟读空隙", timeout=12_000)
        assert len(page.evaluate("starts")) == 3

        # JS timers and Web Audio have separate clocks. Advance past the old
        # gap while the manual replay is still sounding, then past the next gap.
        page.keyboard.press("Control+Space")
        page.wait_for_function("starts.length >= 4")
        page.clock.fast_forward(10_000)
        assert page.evaluate("starts.length") == 4, "Old speaking gap restarted manual playback"
        expect(gap).to_contain_text("跟读空隙", timeout=12_000)
        page.clock.fast_forward(10_000)
        page.wait_for_function("starts.length >= 5")
        page.keyboard.press("Control+Space")
        page.clock.fast_forward(10_000)
        assert page.evaluate("starts.length") == 5, "Paused loop restarted"
        page.keyboard.press("Control+Space")
        page.wait_for_function("starts.length >= 6")
        expect(gap).to_contain_text("跟读空隙", timeout=12_000)
        page.keyboard.press("Alt+ArrowRight")
        expect(page.get_by_test_id("segment-counter")).to_have_text("02/04")
        page.clock.fast_forward(10_000)
        assert page.evaluate("starts.length") == 6, "Old speaking gap followed the next segment"
    finally:
        page.close()


def verify_trash_during_playback(page, clip_id):
    # Hold a real, playable response until the clip has left the library.
    page.evaluate("""() => {
        window.audioStarts = 0;
        const decode = AudioContext.prototype.decodeAudioData;
        AudioContext.prototype.decodeAudioData = async function (...args) {
            const buffer = await decode.apply(this, args);
            window.audioDecoded = true;
            return buffer;
        };
        const start = AudioBufferSourceNode.prototype.start;
        AudioBufferSourceNode.prototype.start = function (...args) {
            window.audioStarts++;
            return start.apply(this, args);
        };
    }""")
    pending = []
    url = f"**/api/clips/{clip_id}/segments/1/audio.wav*"
    page.route(url, pending.append, times=1)
    with page.expect_request(url):
        page.get_by_test_id("play-toggle-btn").click()
    response = pending[0].fetch()
    assert response.ok
    page.get_by_test_id("trash-" + clip_id).press("Enter")
    expect(page.get_by_test_id("clip-item-" + clip_id)).to_have_count(0)
    with page.expect_response(url):
        pending[0].fulfill(response=response)
    page.wait_for_function("window.audioDecoded")
    assert page.evaluate("window.audioStarts") == 0, "Trashed clip started playing"
    page.get_by_test_id("play-toggle-btn").click()
    page.wait_for_function("window.audioStarts === 1")


def verify_empty_trash(page, base_url, clip_id):
    toggle = page.get_by_test_id("toggle-trash")
    empty = page.get_by_test_id("empty-trash")
    confirm = page.get_by_test_id("confirm-empty-trash")
    cancel = page.get_by_test_id("cancel-empty-trash")
    restore = page.get_by_test_id("restore-" + clip_id)
    trash = base_url + "/api/trash"

    page.get_by_test_id("clip-item-" + clip_id).click()
    expect(page.get_by_test_id("clip-item-" + clip_id)).to_have_attribute("aria-current", "true")
    page.keyboard.press("Control+2")
    page.get_by_test_id("dictation-input").fill("draft in Trash")
    page.keyboard.press("Control+1")
    # Removing the active clip must not cancel an in-flight selection of another.
    other = CLIP_FIXTURES[1]["id"]
    detail = base_url + "/api/clips/" + other
    pending = []
    page.route(detail, pending.append, times=1)
    with page.expect_request(detail):
        page.get_by_test_id("clip-item-" + other).click()
    page.get_by_test_id("trash-" + clip_id).click()
    expect(restore).to_be_visible()
    pending.pop().continue_()
    expect(page.get_by_test_id("clip-item-" + other)).to_have_attribute("aria-current", "true")
    before = page.request.get(trash).json()
    assert [item["id"] for item in before] == [clip_id]

    empty.press("Enter")
    expect(cancel).to_be_focused()
    expect(page.get_by_test_id("trash-list")).to_contain_text("1 个片段和对应的听写草稿")
    expect(page.get_by_test_id("trash-list")).to_contain_text("学习笔记和笔记原声会保留")
    expect(confirm).to_have_text("永久删除")
    cancel.press("Enter")
    expect(empty).to_be_focused()
    empty.dblclick()
    expect(confirm).to_be_visible()
    page.reload(wait_until="networkidle")

    # A reused host address can point to a different library with the same IDs.
    foreign = [{**before[0], "library_key": "another-library"}]
    page.route(trash, lambda route: route.fulfill(json=foreign), times=1)
    toggle.click()
    expect(page.locator("#status-message.is-error")).to_contain_text("重新打开")
    expect(empty).to_have_count(0)
    toggle.click()
    expect(empty).to_be_visible()
    expect(confirm).to_be_hidden()
    assert page.request.get(trash).json() == before

    # A mismatched response cannot prove deletion. Keep the draft and ask again.
    def has_draft():
        return page.evaluate("""() => Object.values(localStorage).includes(JSON.stringify("draft in Trash"))""")

    page.route(trash, lambda route: route.fulfill(json={"deleted": ["unexpected"]}), times=1)
    empty.click()
    confirm.click()
    expect(page.locator("#status-message.is-error")).to_contain_text("请核对回收站里剩余的片段")
    expect(confirm).to_be_hidden()
    expect(restore).to_be_enabled()
    assert has_draft()

    # Another window moves our active clip to Trash while this library stays open.
    restore.click()
    active = page.get_by_test_id("clip-item-" + clip_id)
    expect(active).to_have_attribute("aria-current", "true")
    toggle.click()
    assert page.request.put(trash + "/" + clip_id, data={"library_key": before[0]["library_key"]}).ok
    toggle.click()
    expect(restore).to_be_visible()
    before = page.request.get(trash).json()

    # Hold the real DELETE while the user presses the button twice.
    pending = []
    page.route(trash, pending.append)
    empty.click()
    with page.expect_request(trash):
        confirm.evaluate("button => { button.click(); button.click(); }")
    expect(empty).to_be_disabled()
    expect(restore).to_be_disabled()
    assert pending[0].request.method == "DELETE"
    assert pending[0].request.post_data_json == {"items": [{"id": clip_id, "token": before[0]["token"]}]}
    pending[0].continue_()
    expect(page.get_by_test_id("trash-list")).to_contain_text("回收站为空")
    assert len(pending) == 1
    expect(empty).to_have_count(0)
    assert page.request.get(trash).json() == []
    assert not has_draft()
    expect(active).to_have_count(0)
    expect(page.locator('[data-testid^="clip-item-"][aria-current="true"]')).to_have_count(1)


def main() -> None:
    if not HOST_BIN.exists():
        raise FileNotFoundError(f"Release binary missing: {HOST_BIN}. Run `cargo build --workspace --release` first.")

    SHOT_DIR.mkdir(parents=True, exist_ok=True)
    tmp_dir = Path(tempfile.mkdtemp(prefix="english_study_e2e_"))
    tmp_clips = tmp_dir / "clips"
    # Synthesize two short fictional clips so the public package needs no data/ fixtures.
    tmp_clips.mkdir(parents=True, exist_ok=True)
    for fixture in CLIP_FIXTURES:
        create_fictional_clip(tmp_clips, fixture)

    interview_id = CLIP_FIXTURES[0]["id"]
    mock_worker = tmp_dir / "mock_worker.py"
    write_mock_import_worker(mock_worker, tmp_clips / interview_id / "audio.wav")

    port = free_port()
    base_url = f"http://127.0.0.1:{port}"
    proc = subprocess.Popen(
        [
            str(HOST_BIN),
            "--host", "127.0.0.1",
            "--port", str(port),
            "--data-dir", str(tmp_clips),
            "--ui-dir", str(UI_DIR),
            "--worker-cmd", str(mock_worker),
        ],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )

    console_errors: list[str] = []
    page_errors: list[str] = []
    http_errors: list[str] = []
    layout_report: dict[str, dict] = {}

    try:
        wait_health(base_url)

        interview_meta = json.loads((tmp_clips / interview_id / "segments.json").read_text())
        seg2 = interview_meta["segments"][1]

        backend_check = verify_structured_backend(
            base_url,
            interview_id,
            tmp_clips / interview_id / "audio.wav",
            seg2["original_start_ms"],
            seg2["original_end_ms"],
            seg2["id"],
        )

        with sync_playwright() as p:
            launch_kwargs = {"headless": True, "args": ["--use-fake-device-for-media-stream"]}
            if CHROME_BIN:
                launch_kwargs["executable_path"] = CHROME_BIN
            browser = p.chromium.launch(**launch_kwargs)
            context = browser.new_context(viewport={"width": 1280, "height": 800})
            page = context.new_page()

            page.on("console", lambda m: console_errors.append(m.text) if m.type == "error" else None)
            page.on("pageerror", lambda e: page_errors.append(str(e)))
            page.on("response", lambda r: http_errors.append(f"{r.status} {r.url}") if r.status >= 400 else None)

            # A broken neighbor must not prevent opening an intact lesson.
            descriptor = tmp_clips / CLIP_FIXTURES[1]["id"] / "segments.json"
            saved = descriptor.read_bytes()
            descriptor.write_bytes(b'{"segments":[')
            page.goto(base_url, wait_until="domcontentloaded")
            expect(page.get_by_test_id("unreadable-clips")).to_contain_text(CLIP_FIXTURES[1]["id"])
            expect(page.get_by_test_id(f"clip-item-{interview_id}")).to_have_attribute("aria-current", "true")
            page.screenshot(path=str(SHOT_DIR / "library-recovery.png"))
            descriptor.write_bytes(saved)
            page.reload(wait_until="networkidle")
            expect(page.get_by_test_id("unreadable-clips")).to_have_count(0)
            expect(page.get_by_test_id("clip-item-" + CLIP_FIXTURES[1]["id"])).to_be_visible()

            verify_library_switch(browser, base_url)
            verify_library(page, tmp_clips)
            verify_grade_order(browser, base_url)
            verify_progress(browser, base_url)
            verify_draft_after_list_failure(browser, base_url)
            verify_slice_during_import(page, base_url)
            clear_study_session(page)
            verify_microphone(page, base_url)
            verify_microphone_input(browser, base_url, console_errors, page_errors)
            verify_playback_speed(browser, base_url)

            clear_study_session(page)
            # 1. Default startup in ZH mode (Stage 1 Select Clip + Mora Brand & Fonts check)
            page.goto(base_url, wait_until="networkidle")
            page.wait_for_selector('[data-testid="locale-toggle"]')
            assert page.title().startswith("Mora"), f"Expected Mora title, got: {page.title()}"
            brand_lockup = page.locator('[data-testid="brand-lockup"]')
            assert brand_lockup.inner_text().strip() == "MORA", f"Expected MORA wordmark, got: {brand_lockup.inner_text()}"
            # Verify local assets & fonts served with zero CDN and loaded by Chromium
            for asset_path, expected_ct in [
                ("/assets/favicon-32.png", "image/png"),
                ("/assets/app-icon-512.svg", "image/svg+xml"),
                ("/fonts/geist-latin.woff2", "font/woff2"),
                ("/fonts/geist-mono-latin.woff2", "font/woff2"),
            ]:
                with urllib.request.urlopen(f"{base_url}{asset_path}", timeout=5.0) as ar:
                    assert ar.status == 200, f"Asset {asset_path} returned {ar.status}"
                    assert expected_ct in (ar.headers.get("Content-Type") or ""), (
                        f"Asset {asset_path} unexpected CT: {ar.headers.get('Content-Type')}"
                    )
            mora_style = page.evaluate("""async () => {
                await document.fonts.ready;
                const loaded = Array.from(document.fonts)
                    .filter((f) => f.status === 'loaded')
                    .map((f) => f.family.replace(/^["']|["']$/g, ''));
                const bodyBg = getComputedStyle(document.body).backgroundColor;
                const clipListBg = getComputedStyle(document.querySelector('.clip-list')).backgroundColor;
                const primaryBtn = document.querySelector('[data-testid="start-blind-btn"]');
                const brandEl = document.querySelector('[data-testid="brand-lockup"]');
                return {
                    loadedFonts: [...new Set(loaded)],
                    bodyBg,
                    clipListBg,
                    primaryBg: getComputedStyle(primaryBtn).backgroundColor,
                    primaryFg: getComputedStyle(primaryBtn).color,
                    brandColor: getComputedStyle(brandEl).color,
                };
            }""")
            assert "Geist" in mora_style["loadedFonts"] and "Geist Mono" in mora_style["loadedFonts"], (
                f"Expected local Geist + Geist Mono loaded: {mora_style}"
            )
            assert mora_style["bodyBg"] == "rgb(248, 249, 246)", f"Expected #f8f9f6 body: {mora_style}"
            assert mora_style["clipListBg"] == "rgb(255, 255, 255)", f"Expected white clip list: {mora_style}"
            assert mora_style["primaryBg"] == "rgb(18, 99, 77)" and mora_style["primaryFg"] == "rgb(255, 255, 255)", (
                f"Expected white text on #12634d primary button: {mora_style}"
            )
            assert mora_style["brandColor"] == "rgb(25, 27, 26)", f"Expected #191b1a wordmark: {mora_style}"
            tab2_text = page.locator('[data-testid="stage-tab-2"]').inner_text()
            assert "盲听" in tab2_text, f"Expected default ZH stage tab, got: {tab2_text}"
            body_s1 = page.inner_text("body")
            interview_title = CLIP_FIXTURES[0]["title"]
            briefing_title = CLIP_FIXTURES[1]["title"]
            assert interview_title in body_s1 and briefing_title in body_s1, (
                "Both synthesized fictional clips must render"
            )
            non_empty_canvas = page.evaluate("""() => {
                const c = document.querySelector('[data-testid="waveform-canvas"]');
                const ctx = c.getContext('2d');
                const data = ctx.getImageData(0, 0, c.width, c.height).data;
                let lit = 0;
                for (let i = 3; i < data.length; i += 4) if (data[i] > 0) lit++;
                return lit > 200;
            }""")
            assert non_empty_canvas, "Waveform canvas must draw visible bars"
            layout_report["1280_zh_pure_s1"] = check_layout_metrics(page, "1280_zh_pure_s1")
            page.screenshot(path=str(SHOT_DIR / "01-zh-select-1280.png"))

            # Jump to Stage 2 segment 2
            page.locator(f"text={interview_title}").first.click()
            page.wait_for_timeout(150)
            page.keyboard.press("Control+2")
            page.wait_for_selector('[data-testid="dictation-input"]')
            page.keyboard.press("Alt+ArrowRight")
            page.wait_for_timeout(200)

            # 2. Zero-leakage Spoiler Guard + Live Hot-Switch (ZH -> EN -> ZH) preserving input & focus!
            probe_words = [w.strip(".,?!'\"") for w in seg2["text"].split() if len(w.strip(".,?!'\"")) >= 7]
            inp = page.locator('[data-testid="dictation-input"]')
            inp.click()
            draft = "partial blind draft text"
            inp.fill(draft)
            reading_size = page.locator(".topbar select#reading-size")
            assert reading_size.locator("option").evaluate_all("opts => opts.map(o => o.value)") == [
                "small", "default", "large"
            ]
            expect(reading_size).to_have_value("default")
            expect(inp).to_have_css("font-size", "23px")
            inp.evaluate("el => el.setSelectionRange(8, 13)")
            for size, font_size in [("small", "20px"), ("large", "26px")]:
                # Playwright select_option alone does not model the focus transfer from a click.
                reading_size.focus()
                reading_size.select_option(size)
                expect(inp).to_be_focused()
                assert inp.evaluate("el => [el.selectionStart, el.selectionEnd]") == [8, 13]
                expect(inp).to_have_css("font-size", font_size)
                expect(inp).to_have_value(draft)

            # Hot-switch ZH -> EN via topbar toggle
            page.locator('[data-testid="locale-toggle"]').click()
            page.wait_for_timeout(120)
            assert "Blind" in page.locator('[data-testid="stage-tab-2"]').inner_text(), "Hot-switch to EN failed"
            assert inp.input_value() == draft, "Hot-switch ZH->EN cleared #dictation-input!"
            sel = page.evaluate("""() => {
                const el = document.querySelector('[data-testid="dictation-input"]');
                return { focused: document.activeElement === el, start: el.selectionStart, end: el.selectionEnd };
            }""")
            assert sel["focused"] and sel["start"] == 8 and sel["end"] == 13, f"Hot-switch lost focus/selection: {sel}"
            vp_en_html = page.locator("#stage-viewport").inner_html().lower()
            for pw in probe_words:
                assert pw.lower() not in vp_en_html, f"SPOILER LEAK after ZH->EN switch: '{pw}'"
            layout_report["1280_en_s2"] = check_layout_metrics(page, "1280_en_s2")

            page.keyboard.press("Alt+u")
            expect(page.get_by_test_id("spoiler-unlocked-text")).not_to_be_empty()
            # Locale and reading size survive a reload. Return to default for screenshots.
            page.reload(wait_until="networkidle")
            page.wait_for_selector('[data-testid="locale-toggle"]')
            assert "Blind" in page.locator('[data-testid="stage-tab-2"]').inner_text(), "localStorage EN locale did not persist across reload"
            expect(reading_size).to_have_value("large")
            reading_size.focus()
            reading_size.select_option("default")
            expect(reading_size).not_to_be_focused()
            page.locator('[data-testid="locale-toggle"]').click()
            page.wait_for_timeout(120)
            assert "盲听" in page.locator('[data-testid="stage-tab-2"]').inner_text(), "Switch back to ZH failed"

            # Resume the same sentence and draft without restoring the unlocked answer.
            expect(page.get_by_test_id("stage-tab-2")).to_have_attribute("aria-pressed", "true")
            expect(page.get_by_test_id("dictation-input")).to_have_value(draft)
            expect(page.get_by_test_id("spoiler-unlocked-text")).to_be_empty()
            vp_zh_html = page.locator("#stage-viewport").inner_html().lower()
            for pw in probe_words:
                assert pw.lower() not in vp_zh_html, f"SPOILER LEAK in ZH Stage 2: '{pw}'"
            page.screenshot(path=str(SHOT_DIR / "02-zh-blind-1280.png"))

            # Hold Alt peek -> release clears. The badge differentiates hidden/peek/unlocked.
            badge = page.locator("#spoiler-status-badge")
            reading_size.select_option("large")
            expect(badge).to_have_css("color", "rgb(25, 36, 31)")
            page.keyboard.down("Alt")
            page.wait_for_function(
                "() => (document.querySelector('[data-testid=\"spoiler-peek-strip\"]')?.innerText || '').trim().length > 0",
                timeout=3000,
            )
            expect(page.locator(".peek-text")).to_have_css("font-size", "23px")
            expect(badge).to_have_css("color", "rgb(18, 99, 77)")
            page.keyboard.up("Alt")
            page.wait_for_function(
                "() => (document.querySelector('[data-testid=\"spoiler-peek-strip\"]')?.innerText || '').trim().length === 0",
                timeout=2000,
            )

            reading_size.select_option("default")

            # Tab focus-safety + 4-tier Diff including apostrophe word +Nora's
            inp = page.locator('[data-testid="dictation-input"]')
            inp.click()
            words = seg2["text"].split()
            flawed_hyp = " ".join(w for idx, w in enumerate(words) if idx not in (1, len(words) // 2))
            notes_file = tmp_clips / interview_id / "blindspots.md"
            original_notes = notes_file.read_bytes()
            inp.fill(flawed_hyp)
            page.keyboard.press("Tab")
            page.wait_for_timeout(120)
            assert page.evaluate("() => document.activeElement?.getAttribute('data-testid')") == "dictation-input"
            page.keyboard.press("Enter")
            page.wait_for_selector('[data-testid="diff-verdict"]', timeout=4000)
            diff_text = page.locator('[data-testid="diff-output"]').inner_text()
            assert "+something" in diff_text and "+Nora's" in diff_text, f"Inline diff missed +something/+Nora's: {diff_text}"
            page.screenshot(path=str(SHOT_DIR / "03-zh-diff-1280.png"))

            # Feedback is per attempt. Neither repeating an error nor fixing it saves a note.
            assert notes_file.read_bytes() == original_notes
            expect(page.get_by_test_id("status-message")).to_contain_text("本次听写")
            expect(page.get_by_test_id("diff-output")).not_to_contain_text("盲点")
            for attempt in (flawed_hyp, seg2["text"]):
                inp.fill(attempt)
                with page.expect_response(lambda r: r.url.endswith("/segments/2/grade")) as response:
                    inp.press("Enter")
                result = response.value.json()
                assert result["report"]["passed"] == (attempt == seg2["text"])
                assert notes_file.read_bytes() == original_notes
            expect(page.get_by_test_id("status-message")).to_contain_text("听写通过")

            expect(page.get_by_test_id("segment-complete")).not_to_be_checked()
            expect(page.get_by_test_id("stage-count")).to_have_text("0/4 · 0%")

            # Soft-gate unlock resets on Alt+ArrowRight
            page.keyboard.press("Alt+u")
            page.wait_for_function(
                "() => (document.querySelector('[data-testid=\"spoiler-unlocked-text\"]')?.innerText || '').trim().length > 0",
                timeout=2000,
            )
            expect(badge).to_have_css("color", "rgb(146, 64, 14)")
            unlocked = page.locator("#spoiler-unlocked-text")
            default_size = unlocked.evaluate("el => parseFloat(getComputedStyle(el).fontSize)")
            reading_size.select_option("large")
            assert unlocked.evaluate("el => parseFloat(getComputedStyle(el).fontSize)") > default_size
            reading_size.select_option("default")
            page.keyboard.press("Alt+ArrowRight")
            page.wait_for_timeout(200)
            assert (page.locator('[data-testid="spoiler-unlocked-text"]').inner_text() or "").strip() == ""

            # 3. Stage 3 Deep Understanding in ZH (verify Chinese Coach explanations + zero duplicate weak forms)
            page.keyboard.press("Alt+ArrowLeft")
            page.wait_for_timeout(150)
            page.keyboard.press("Control+3")
            page.wait_for_selector('[data-testid="stage-view-3"]', timeout=3000)
            page.wait_for_function(
                "() => (document.querySelector('[data-testid=\"coach-notes\"]')?.innerText || '').includes('习语') || (document.querySelector('[data-testid=\"coach-notes\"]')?.innerText || '').includes('语速')",
                timeout=3000,
            )
            expect(page.get_by_test_id("segment-complete")).not_to_be_checked()
            expect(page.locator(".deep-active-text")).to_have_css("font-size", "29px")
            expect(page.locator(".weak-form-note").first).to_have_css("font-size", "16px")
            wf_cards = page.locator('[data-testid="coach-weak-forms"] .weak-form-phrase').all_inner_texts()
            wf_lower = [x.strip().lower() for x in wf_cards]
            assert len(wf_lower) == len(set(wf_lower)), f"Duplicate weak-form cards: {wf_cards}"
            coach_wf_text = page.locator('[data-testid="coach-weak-forms"]').inner_text()
            assert "缩读" in coach_wf_text or "弱读" in coach_wf_text, f"Expected ZH weak-form explanations: {coach_wf_text}"
            page.locator('[data-testid="blindspot-phrase-input"]').fill("keep it together")
            page.locator('[data-testid="blindspot-note-input"]').fill("保持镇定，注意连读弱读")
            page.locator('[data-testid="blindspot-submit-btn"]').click()
            page.wait_for_function(
                "() => (document.querySelector('[data-testid=\"blindspot-list\"]')?.innerText || '').includes('保持镇定')",
                timeout=3000,
            )
            page.evaluate("() => { const v = document.getElementById('stage-viewport'); if (v) v.scrollTop = 0; }")
            page.screenshot(path=str(SHOT_DIR / "04-zh-deep-1280.png"))

            # 4. Stage 4 Extreme Recitation in ZH (L1 zero-leak + Chorusing)
            page.keyboard.press("Control+4")
            page.wait_for_selector('[data-testid="stage-view-4"]', timeout=3000)
            cue_l0 = page.locator('[data-testid="cue-display"]').inner_text()
            page.keyboard.press("Alt+1")
            page.wait_for_timeout(120)
            cue_l1 = page.locator('[data-testid="cue-display"]').inner_text()
            assert cue_l0 != cue_l1
            assert "there's" not in cue_l1.lower() and "\nthat" not in cue_l1.lower(), f"L1 leaked glue words: {cue_l1}"
            page.keyboard.press("Alt+c")
            page.wait_for_timeout(120)
            page.screenshot(path=str(SHOT_DIR / "05-zh-recite-1280.png"))
            page.keyboard.press("Alt+c")

            # 5. Bilingual Ctrl+K search in ZH mode (both "speed" and "语速" match!)
            page.keyboard.press("Control+k")
            page.wait_for_selector('[data-testid="cmd-palette-input"]', timeout=2000)
            pal_inp = page.locator('[data-testid="cmd-palette-input"]')
            pal_inp.fill("speed")
            page.wait_for_timeout(120)
            pal_en_q = page.locator('[data-testid="cmd-palette-list"]').inner_text()
            assert "0.8x" in pal_en_q and "1.0x" in pal_en_q, f"Bilingual search 'speed' failed in ZH mode: {pal_en_q}"
            pal_inp.fill("语速")
            page.wait_for_timeout(120)
            pal_zh_q = page.locator('[data-testid="cmd-palette-list"]').inner_text()
            assert "0.8x" in pal_zh_q and "1.0x" in pal_zh_q, f"Bilingual search '语速' failed in ZH mode: {pal_zh_q}"
            page.screenshot(path=str(SHOT_DIR / "06-zh-palette-1280.png"))
            page.keyboard.press("Escape")

            # 6. Narrow 1024x700 viewport layout experiment: pure ZH vs ?labelStyle=bilingual vs EN
            page.set_viewport_size({"width": 1024, "height": 700})
            page.keyboard.press("Control+2")
            page.wait_for_timeout(180)
            layout_report["1024_zh_pure_s2"] = check_layout_metrics(page, "1024_zh_pure_s2")
            page.screenshot(path=str(SHOT_DIR / "07-compare-pure-1024.png"))

            page.locator('[data-testid="locale-toggle"]').click()
            page.wait_for_timeout(150)
            layout_report["1024_en_s2"] = check_layout_metrics(page, "1024_en_s2")
            page.locator('[data-testid="locale-toggle"]').click()
            page.wait_for_timeout(120)

            # Optional bilingual labelStyle probe if supported
            page.goto(f"{base_url}/?labelStyle=bilingual", wait_until="networkidle")
            page.wait_for_selector('[data-testid="stage-tab-2"]')
            page.keyboard.press("Control+2")
            page.wait_for_timeout(180)
            layout_report["1024_zh_bilingual_s2"] = check_layout_metrics(page, "1024_zh_bilingual_s2")
            page.screenshot(path=str(SHOT_DIR / "08-compare-bilingual-1024.png"))

            # 7. Stage 1 YouTube Import flow (real study-host + mock isolated worker)
            page.set_viewport_size({"width": 1280, "height": 800})
            page.goto(base_url, wait_until="networkidle")
            page.keyboard.press("Control+1")
            page.wait_for_selector('[data-testid="toggle-import-btn"]')
            # Open via Ctrl+K bilingual search
            page.keyboard.press("Control+k")
            page.wait_for_selector('[data-testid="cmd-palette-input"]')
            page.locator('[data-testid="cmd-palette-input"]').fill("youtube")
            page.wait_for_timeout(100)
            page.keyboard.press("Enter")
            page.wait_for_selector('[data-testid="yt-url-input"]', timeout=2000)

            verify_youtube_errors(browser, base_url)
            verify_changed_youtube_url(page)
            page.locator('[data-testid="yt-probe-btn"]').click()
            page.wait_for_selector('[data-testid="yt-chapters-list"]', timeout=4000)
            chapters_text = page.locator('[data-testid="yt-chapters-list"]').inner_text()
            assert "Calm teams" in chapters_text and "small teams" in chapters_text, f"Missing chapters: {chapters_text}"

            # Chapter times are informational. The source includes all chapters.
            expect(page.get_by_test_id("yt-probe-result")).to_contain_text("1:32:41")
            expect(page.get_by_test_id("yt-chapter-item-1")).to_contain_text("8:14")
            page.get_by_test_id("yt-chapter-item-1").click()
            expect(page.get_by_test_id("yt-title-input")).to_have_value("Studio Session: Calm Teams and Clear Habits")
            expect(page.get_by_test_id("yt-start-input")).to_have_count(0)
            expect(page.get_by_test_id("yt-keep-video")).not_to_be_checked()
            layout_report["1280_zh_yt_import"] = check_layout_metrics(page, "1280_zh_yt_import")
            page.screenshot(path=str(SHOT_DIR / "09-zh-yt-import-1280.png"))

            # Check 1024px EN layout with panel open
            page.set_viewport_size({"width": 1024, "height": 700})
            page.locator('[data-testid="locale-toggle"]').click()
            page.wait_for_timeout(120)
            layout_report["1024_en_yt_import"] = check_layout_metrics(page, "1024_en_yt_import")
            page.screenshot(path=str(SHOT_DIR / "10-en-yt-import-1024.png"))

            # Fail during model download, retry, and switch locale before opening Stage 2.
            verify_model_download(page, tmp_dir)
            page.wait_for_selector('[data-testid="yt-import-progress"]', timeout=3000)
            page.locator('[data-testid="locale-toggle"]').click()
            page.wait_for_selector('[data-testid="clip-item-yt-full-66696374636c6970303031"]', timeout=8000)
            assert page.locator('[data-testid="clip-item-yt-full-66696374636c6970303031"]').evaluate("el => el.classList.contains('is-selected')")
            page.keyboard.press("Control+2")
            page.wait_for_selector('[data-testid="dictation-input"]', timeout=3000)
            vp_imported_html = page.locator("#stage-viewport").inner_html().lower()
            assert "workshop" not in vp_imported_html, "SPOILER LEAK on freshly imported YouTube clip!"

            # Move the imported clip to Trash, reopen the app and restore it.
            imported = "yt-full-66696374636c6970303031"
            files = [tmp_clips / imported / name for name in ("audio.wav", "segments.json", "blindspots.md", "video.mp4")]
            stored = page.request.get(f"{base_url}/api/clips/{imported}").json()["clip"]
            assert stored["youtube"]["has_video"] and stored["words"][0]["start_ms"] == 200
            page.keyboard.press("Control+1")
            page.get_by_test_id("toggle-import-btn").click()
            page.get_by_test_id("yt-url-input").fill("https://youtu.be/fictclip001?t=3000")
            page.get_by_test_id("yt-probe-btn").click()
            expect(page.get_by_test_id("yt-import-submit-btn")).to_have_text("打开练习")
            expect(page.get_by_test_id("yt-keep-video")).to_have_count(0)
            with page.expect_response("**/api/import/clip") as reuse:
                page.get_by_test_id("yt-import-submit-btn").click()
            assert reuse.value.json()["stage"] == "saved"
            expect(page.get_by_test_id("yt-import-submit-btn")).to_have_count(0)
            before = [file.read_bytes() for file in files]
            page.keyboard.press("Control+1")
            verify_trash_during_playback(page, imported)
            page.reload(wait_until="networkidle")
            expect(page.get_by_test_id("clip-item-" + imported)).to_have_count(0)
            in_trash = page.request.post(f"{base_url}/api/import/probe", data={"url": "https://youtu.be/fictclip001?t=2"})
            assert in_trash.status == 409 and in_trash.json()["error"] == "video in Trash"
            page.get_by_test_id("toggle-trash").press("Enter")
            expect(page.get_by_test_id("trash-list")).to_contain_text("MiB")
            page.screenshot(path=str(SHOT_DIR / "trash.png"))
            page.get_by_test_id("restore-" + imported).press("Enter")
            expect(page.get_by_test_id("clip-item-" + imported)).to_have_attribute("aria-current", "true")
            expect(page.get_by_test_id("restore-" + imported)).to_have_count(0)
            assert [file.read_bytes() for file in files] == before

            # A delayed detail response must not reactivate a trashed clip.
            pending = []
            detail = f"{base_url}/api/clips/{interview_id}"
            saved_detail = page.request.get(detail).json()
            page.route(detail, pending.append, times=1)
            with page.expect_request(detail):
                page.get_by_test_id("clip-item-" + interview_id).click()
            page.get_by_test_id("trash-" + interview_id).click()
            expect(page.get_by_test_id("restore-" + interview_id)).to_be_visible()
            with page.expect_response(detail):
                pending[0].fulfill(json=saved_detail)
            page.wait_for_load_state("networkidle")
            expect(page.get_by_test_id("clip-item-" + imported)).to_have_attribute("aria-current", "true")
            page.get_by_test_id("restore-" + interview_id).click()
            expect(page.get_by_test_id("clip-item-" + interview_id)).to_have_attribute("aria-current", "true")

            # Keep a previously probed source open elsewhere across permanent deletion.
            stale = browser.new_page()
            stale.goto(base_url, wait_until="networkidle")
            stale.get_by_test_id("toggle-import-btn").click()
            stale.get_by_test_id("yt-url-input").fill("https://youtu.be/fictclip001?t=30")
            stale.get_by_test_id("yt-probe-btn").click()
            open_saved = stale.get_by_test_id("yt-import-submit-btn")
            expect(open_saved).to_have_text("打开练习")
            verify_empty_trash(page, base_url, imported)
            with stale.expect_response("**/api/import/clip") as missing:
                open_saved.click()
            assert missing.value.status == 409
            assert missing.value.request.post_data_json["reuse_only"] is True
            expect(stale.get_by_test_id("yt-import-error")).to_contain_text("重新解析")
            expect(open_saved).to_have_count(0)
            assert not (tmp_clips / imported).exists()
            stale.close()
            browser.close()

        rss_kb = read_proc_rss_kb(proc.pid)
        assert not console_errors, f"Console errors: {console_errors}"
        assert not page_errors, f"Page errors: {page_errors}"
        assert not http_errors, f"HTTP errors: {http_errors}"

        summary = {
            "status": "PASS",
            "host_rss_mb": round(rss_kb / 1024.0, 2),
            "console_errors": len(console_errors),
            "page_errors": len(page_errors),
            "http_errors": len(http_errors),
            "backend_structured_check": backend_check,
            "layout_metrics": layout_report,
            "screenshots": sorted(str(p) for p in SHOT_DIR.glob("*.png")),
        }
        print(json.dumps(summary, indent=2, ensure_ascii=False))
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            proc.kill()
        shutil.rmtree(tmp_dir, ignore_errors=True)


if __name__ == "__main__":
    main()
