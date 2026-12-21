"""Offline two-hour progressive import, failure and restart in a temporary library.

Run with uv run --with numpy --with playwright python3 scripts/verify_transcription.py
after building the release host. Only media acquisition and speech inference are fake.
"""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

from playwright.sync_api import expect, sync_playwright
from verify_e2e import CHROME_BIN, HOST_BIN, SHOT_DIR, UI_DIR, create_fictional_clip, free_port, wait_health


WORKER = r'''
import ingest_worker as iw
import json, sys, time, wave
from pathlib import Path

root = Path(__file__).parent
info = {"id": "example0123", "title": "Talk " + "🎙" * 58, "channel": "Studio", "duration": 7200,
        "formats": [{"format_id": "140", "acodec": "aac", "vcodec": "none"}]}

def download(url, fmt, tmp, keep_video):
    path = tmp / "source"
    path.touch()
    return path

def convert(ffmpeg, media, wav, offset, trim):
    with wave.open(str(wav), "wb") as out:
        out.setparams((1, 2, 16000, 0, "NONE", ""))
        for _ in range(120):
            out.writeframesraw(bytes(32000 * 60))

def recognize(audio, model):
    if "thought" in sys.argv:
        wait_for("extend")
        if not (root / "retry").exists():
            def disk_full(*args):
                (root / "disk-full").touch()
                raise OSError("out of space")
            Path.replace = disk_full
        return [iw.WordTok("for", 2.1, 2.4), iw.WordTok("another", 2.4, 2.8),
                iw.WordTok("meeting.", 2.8, 3.5)]
    return [iw.WordTok("We", 122, 122.5), iw.WordTok("left", 122.5, 123),
            iw.WordTok("early.", 123, 124)]

def wait_for(gate):
    deadline = time.monotonic() + 30
    while not (root / gate).exists():
        if time.monotonic() > deadline:
            raise RuntimeError("timeout at " + gate)
        time.sleep(.05)

emit = iw.emit_progress
def progress(*args, **kwargs):
    emit(*args, **kwargs)
    count = kwargs.get("published_batches")
    if count == 1:
        wait_for("priority")
    elif count == 2:
        wait_for("practice")
    elif count == 3:
        raise iw.MediaError("simulated failure after publication")
    elif count == 4:
        wait_for("finish")

if sys.argv[1] == "resume":
    (root / "resumed").touch()
iw.emit_progress = progress
iw._extract_youtube_info = lambda url: info
iw._cached_thumbnail = lambda video_id: None
iw._download_source = download
iw.resolve_ffmpeg_exe = lambda: "ffmpeg"
iw._run_ffmpeg_to_wav = convert
iw.transcribe_wav_local = recognize
sys.exit(iw.main())
'''


def verify(root, page):
    port = free_port()
    url = f"http://127.0.0.1:{port}"
    clips = root / "clips"
    clips.mkdir()
    executable = root / "worker"
    executable.write_text(f"#!{sys.executable}\nimport sys\nsys.path.insert(0, {str(Path(__file__).parent.resolve())!r})\n" + WORKER)
    executable.chmod(0o700)
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.route("**/*", lambda route: route.continue_() if route.request.url.startswith(url + "/") else route.abort())

    def host():
        return subprocess.Popen([str(HOST_BIN), "--host", "127.0.0.1", "--port", str(port),
                                 "--data-dir", str(clips), "--ui-dir", str(UI_DIR),
                                 "--worker-cmd", str(executable)])

    item = page.get_by_test_id
    status = item("transcription")
    draft = item("dictation-input")
    count = item("stage-count")
    mark = item("segment-complete")
    clip_id = "yt-full-" + "example0123".encode().hex()
    snapshot = clips / clip_id / "segments.json"
    api = url + "/api/clips/" + clip_id
    proc = host()
    try:
        wait_health(url)
        page.goto(url, wait_until="networkidle")
        if not item("yt-url-input").is_visible():
            item("toggle-import-btn").click()
        item("yt-url-input").fill("https://youtu.be/example0123")
        item("yt-probe-btn").click()
        # The 120-code-unit input limit falls inside the last surrogate pair.
        expect(item("yt-title-input")).to_have_value("Talk " + "🎙" * 57)
        item("yt-title-input").fill("")  # Fall back to the probe title on submit.
        with page.expect_response(url + "/api/import/clip") as imported:
            item("yt-import-submit-btn").click()
        assert imported.value.ok, imported.value.text()
        assert imported.value.request.post_data_json["title"] == "Talk " + "🎙" * 57
        expect(status).to_contain_text("2%", timeout=12000)
        item("start-blind-btn").click()
        expect(count).to_have_text("0")
        draft.fill("opening draft")
        item("stage-tab-1").click()
        library = page.request.get(api).json()["library_key"]
        request = {"library_key": library, "priority_ms": 7200000}
        assert page.request.post(api + "/transcription", data=request).status == 400
        item("range-start").fill("50:00")
        with page.expect_response(api + "/transcription") as scheduled:
            item("range-jump").click()
        assert scheduled.value.ok
        assert scheduled.value.request.post_data_json == {"library_key": library, "priority_ms": 3000000}
        expect(status).to_contain_text("50:00")
        with page.expect_response(api + "/practice") as pin:
            (root / "priority").touch()
            expect(status).to_contain_text("5%")
        assert pin.value.ok and pin.value.request.post_data_json["library_key"] == library
        expect(draft).to_have_value("")
        info = json.loads(snapshot.read_text())
        assert info["transcription"]["completed"] == [0, 16]
        target = info["segments"][1]
        assert target["original_start_ms"] == 3000000
        item("stage-tab-1").click()
        item("slice-end-select").select_option(index=1)
        expect(item("slice-submit-btn")).to_be_disabled()
        expect(item("slice-submit-btn")).to_contain_text("转写")
        gap = {"new_id": "gap", "title": "Gap", "start_segment_id": info["segments"][0]["id"],
               "end_segment_id": target["id"]}
        assert page.request.post(api + "/slice", data=gap).status == 400
        assert not (clips / "gap").exists()
        item("slice-start-select").select_option(index=1)
        expect(item("slice-submit-btn")).to_be_enabled()
        item("stage-tab-2").click()
        draft.fill("minute fifty")
        with page.expect_response(api + "/progress") as progress:
            mark.check()
        assert progress.value.ok and progress.value.request.post_data_json["library_key"] == library
        expect(count).to_have_text("1")
        (root / "practice").touch()
        expect(status).to_be_enabled()
        expect(status).to_contain_text("7%")
        expect(draft).to_have_value("minute fifty")
        expect(mark).to_be_checked()
        data = page.request.get(api).json()
        key = data["progress"]["keys"][2]
        assert data["progress"]["marks"][key] == ["BlindDictation"]
        assert data["progress"]["total"] is None
        assert page.request.get(api + f"/segments/{target['id']}/audio.wav").body()[:4] == b"RIFF"
        page.screenshot(path=SHOT_DIR / "transcription-interrupted.png")
        proc.terminate()
        proc.wait(timeout=10)

        # Simulate a later punctuation pass editing the stored transcript.
        info = json.loads(snapshot.read_text())
        assert info["segments"][-1] == target
        info["segments"][-1:] = [
            dict(target, text="We left.", revision=1, original_end_ms=3001000),
            dict(target, text="Early.", revision=1, id=target["id"] + 1, original_start_ms=3001000),
        ]
        info["words"][-2]["text"] = "left."
        snapshot.write_text(json.dumps(info))
        proc = host()
        wait_health(url)
        page.reload(wait_until="networkidle")
        expect(status).to_contain_text("10%", timeout=8000)
        assert (root / "resumed").is_file()
        expect(draft).to_have_value("minute fifty")
        expect(mark).to_be_checked()
        assert "We left early." not in page.locator("body").inner_text()
        data = page.request.get(api).json()
        assert data["clip"]["segments"][-1]["text"] == target["text"]
        assert data["clip"]["words"][-2]["text"] == "left"
        assert data["progress"]["keys"][-1] == key
        (root / "finish").touch()
        expect(status).to_be_hidden(timeout=15000)
        expect(count).to_have_text("1/40 · 3%")
        expect(draft).to_have_value("minute fifty")
        expect(mark).to_be_checked()
        assert page.request.get(api).json()["progress"]["keys"][16] == key
        trash = url + "/api/trash"
        assert page.request.put(trash + "/" + clip_id, data={"library_key": library}).ok
        confirmation = page.request.get(trash).json()
        assert len(confirmation) == 1 and confirmation[0]["id"] == clip_id
        items = [{"id": clip_id, "token": confirmation[0]["token"]}]
        deleted = page.request.delete(trash, data={"items": items})
        assert deleted.ok, deleted.text()
        assert not snapshot.parent.exists()
        # A and B are already present. C completes the thought across a batch
        # boundary without changing either immediate neighbor of A.
        def group(i, start, end, text):
            return dict(id=i, text=text, original_start_ms=start, original_end_ms=end,
                        padded_start_ms=start, padded_end_ms=end)
        # The core accepts checkpoints without word timings or proper nouns.
        del info["words"], info["proper_nouns"]
        create_fictional_clip(clips, dict(
            info, id="thought", title="Meeting", duration_ms=8000, pitch_hz=170,
            transcription={"batch_ms": 4000, "completed": [0]},
            segments=[group(1, 2000, 3000, "I was running"), group(2, 3000, 4000, "late")],
        ))
        # A resume without a priority must not launch a worker for linked material.
        for path in (clips / "thought", clips / "thought/segments.json", clips / "thought/audio.wav"):
            outside = path.rename(root / "outside")
            path.symlink_to(outside)
            resumed = page.request.post(url + "/api/clips/thought/transcription",
                                        data={"library_key": library, "priority_ms": None})
            assert resumed.status == 409, resumed.text()
            path.unlink()
            outside.rename(path)
        page.reload(wait_until="networkidle")
        item("stage-tab-3").click()
        sentence = item("deep-segment-text")
        expect(sentence).to_have_text("I was running late")
        item("note-options").click()
        item("new-note-comment").fill("draft across batches")
        item("blindspot-note-input").fill("keep this separate draft")
        checkpoint = clips / "thought/segments.json"
        saved_bytes = checkpoint.read_bytes()
        (root / "extend").touch()
        expect(status).to_be_enabled(timeout=10000)
        assert (root / "disk-full").exists() and checkpoint.read_bytes() == saved_bytes
        (root / "retry").touch()
        status.click()
        expect(status).to_be_hidden(timeout=10000)
        expect(sentence).to_have_text("I was running late for another meeting.")
        expect(item("new-note-comment")).to_have_value("draft across batches")
        expect(item("blindspot-note-input")).to_have_value("keep this separate draft")
        with page.expect_response(url + "/api/clips/thought/segments/1/notes") as saved:
            item("save-note-btn").click()
        assert saved.value.ok, saved.value.text()
        note = page.request.get(url + "/api/notes").json()["notes"][0]
        assert note["sentence"] == sentence.inner_text() and note["comment"] == "draft across batches"
        assert not errors, errors
        print("First practice, 50:00 priority, slice gaps, interruption, split, restart, 40/40 batches, "
              "Trash, linked sources, cross-batch notes and drafts passed")
    finally:
        proc.terminate()
        proc.wait(timeout=10)


if __name__ == "__main__":
    SHOT_DIR.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as p:
        browser = p.chromium.launch(executable_path=CHROME_BIN or None)
        verify(Path(tmp), browser.new_page(viewport={"width": 1024, "height": 700}))
        browser.close()
