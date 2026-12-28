"""Exercise the real host, a loopback-only Chat Completions stub and desktop CSP."""
import json
import tempfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from time import sleep

from playwright.sync_api import expect, sync_playwright

from verify_e2e import CLIP_FIXTURES, ROOT, SHOT_DIR, create_fictional_clip
from verify_notes import session

TOKEN = "synthetic-only-credential"
LESSON = {
    "translation": "我快迟到了。",
    "meaning": "running late 表示快迟到了。",
    "culture": "见面迟到时常提前告知。",
    "structure": "I 是主语。",
    "examples": ["I was running early."],
    "variation": "early 表示时间提前。",
    "pronunciation": "可留意 was 的弱读和 late 的重音。",
}


class Gateway(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        assert self.path == "/v1/chat/completions"
        assert self.headers.get("Authorization") == "Bearer " + TOKEN
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert body["model"] == "fiction"
        assert set(body) == {"model", "messages", "stream"}
        assert "PRIVATE" not in json.dumps(body) and TOKEN not in json.dumps(body)
        message = json.loads(body["messages"][1]["content"])
        self.server.calls.append(message)
        sleep(.18)
        lesson = LESSON
        if message["language"] == "English":
            lesson = dict(LESSON, translation="我就要迟到了。", meaning="Running late means behind schedule.")
        content = "这里的 early 表示时间提前。" if "question" in message else json.dumps(lesson)
        if self.server.echo:
            content = TOKEN
        response = json.dumps({"choices": [{"message": {"content": content}}]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(response)))
        self.end_headers()
        self.wfile.write(response)


def wait_calls(page, calls, n):
    for _ in range(100):
        if len(calls) >= n:
            break
        page.wait_for_timeout(50)
    page.wait_for_timeout(300)
    assert len(calls) == n, calls


def verify_translation_cache(driver, clips, gateway):
    fixture = CLIP_FIXTURES[0]
    segment = {**fixture["segments"][0], "text": "I was running late."}
    create_fictional_clip(clips, {**fixture, "segments": [segment]})
    with session(driver, clips) as page:
        by_id = page.get_by_test_id
        api = page.url + "api/coach"
        config = dict(model="fiction", endpoint=f"http://127.0.0.1:{gateway.server_port}/v1")
        assert page.request.put(api, data=dict(config, enabled=True, language="zh", api_key=TOKEN)).ok
        page.keyboard.press("Control+2")
        by_id("translation-toggle").click()
        expect(by_id("practice-translation")).to_have_text(LESSON["translation"])
        assert len(gateway.calls) == 1

        # Teaching language changes explanations, never the target of the Chinese translation.
        assert page.request.put(api, data=dict(config, enabled=False, language="en")).ok
        coach = page.url + f'api/clips/{fixture["id"]}/segments/1/coach'
        assert page.request.get(coach).json()["translation"] == LESSON["translation"]
        # A transcript translation arriving later must not replace the one the learner just read.
        path = clips / fixture["id"] / "segments.json"
        data = json.loads(path.read_text())
        data["segments"][0]["translation"] = "我当时快要迟到了。"
        path.write_text(json.dumps(data))
        page.keyboard.press("Control+4")
        by_id("translation-toggle").click()
        expect(by_id("practice-translation")).to_have_text(LESSON["translation"])
        assert page.request.put(api, data=dict(config, enabled=True, language="en", api_key=TOKEN)).ok
        page.keyboard.press("Control+2")
        by_id("translation-toggle").click()
        expect(by_id("practice-translation")).to_have_text(LESSON["translation"])
        assert len(gateway.calls) == 1
        page.keyboard.press("Control+3")
        expect(by_id("coach-section-0")).to_contain_text("behind schedule")
        expect(page.locator(".note-translation")).to_have_text(LESSON["translation"])
        assert [c["language"] for c in gateway.calls] == ["Simplified Chinese", "English"]

        # The same segment id with a new neighbor must not pick up either old translation.
        data["segments"].append(fixture["segments"][1])
        path.write_text(json.dumps(data))
        assert page.request.get(coach).json()["translation"] == data["segments"][0]["translation"]
        del data["segments"][0]["translation"]
        path.write_text(json.dumps(data))
        assert not page.request.get(coach).json()["translation"]
        assert len(gateway.calls) == 2


def verify(driver, clips, gateway):
    calls = gateway.calls
    fixture = CLIP_FIXTURES[0]
    texts = ["I was running.", "We called.", "You left.", "They came.", "She stayed."]
    source = {
        **fixture, "title": "PRIVATE_TITLE", "segments": [
            {"id": 90 - i, "text": text, "original_start_ms": i * 2100,
             "original_end_ms": i * 2100 + 1900}
            for i, text in enumerate(texts)
        ],
    }
    create_fictional_clip(clips, source)
    root = clips / source["id"]
    base = "api/clips/" + source["id"] + "/segments/90/"
    endpoint = "http://127.0.0.1:%d/v1" % gateway.server_port
    with session(driver, clips) as page:
        desktop = (ROOT / "src-tauri/src/main.rs").read_text()
        csp = desktop.split('const CSP: &str = "', 1)[1].split('"', 1)[0]

        def desktop_headers(route):
            response = route.fetch()
            route.fulfill(response=response, headers={**response.headers, "content-security-policy": csp})

        page.route(page.url, desktop_headers)
        page.reload(wait_until="networkidle")
        by_id = page.get_by_test_id
        api = page.url + "api/coach"
        coach = page.url + base + "coach"
        ask = page.url + base + "ask"
        request = page.request
        assert request.post(coach, data={}).status == 409
        assert request.put(api, headers={"Origin": "https://example.invalid"}, data={}).status == 403
        assert request.put(api, data={"enabled": True, "model": "x", "language": "zh",
                                      "endpoint": "http://example.invalid"}).status == 400
        page.keyboard.press("Control+2")
        by_id("dictation-input").fill("PRIVATE_DRAFT")
        page.keyboard.press("Control+3")
        by_id("note-options").click()
        by_id("new-note-comment").fill("PRIVATE_NOTE")
        by_id("save-note-btn").click()
        by_id("coach-settings").click()
        by_id("coach-endpoint").fill(endpoint)
        by_id("coach-model").fill("fiction")
        page.screenshot(path=SHOT_DIR / "coach-settings.png")
        by_id("coach-key").fill(TOKEN)
        assert not calls
        by_id("coach-enabled").check()
        by_id("coach-save").click()
        expect(page.locator(".note-translation")).to_have_text(LESSON["translation"])
        wait_calls(page, calls, 3)
        assert [c["sentence"] for c in calls] == texts[:3]
        assert all(set(c) == {"language", "sentence", "previous", "next"} for c in calls)
        assert all(c["previous"] == (texts[i-1] if i else None) and c["next"] == texts[i+1]
                   for i, c in enumerate(calls))
        assert TOKEN not in request.get(api).text()
        expect(by_id("coach-key")).to_have_value("")
        assert TOKEN not in page.evaluate("JSON.stringify(localStorage)")
        assert all(TOKEN.encode() not in file.read_bytes() for file in clips.rglob("*.json"))
        by_id("coach-section-3").locator("summary").click()
        expect(page.locator("[data-study-example]").first).to_be_visible()
        page.screenshot(path=SHOT_DIR / "coach-lesson.png")
        # Returning to the first segment replaces any lookahead that hasn't started.
        with page.expect_request("**/segments/87/coach", timeout=5000):
            page.keyboard.press("Alt+ArrowRight")
        expect(by_id("deep-segment-text")).to_have_text(texts[1])
        page.keyboard.press("Alt+ArrowLeft")
        expect(by_id("deep-segment-text")).to_have_text(texts[0])
        wait_calls(page, calls, 4)
        assert [c["sentence"] for c in calls] == texts[:4]
        expect(page.locator("[data-study-example]").first).to_be_visible()
        by_id("note-options").click()
        by_id("include-explanation").first.check()
        with page.expect_response("**/segments/90/notes") as saved:
            by_id("save-note-btn").click()
        note = saved.value.json()
        assert note["explanations"] == [LESSON["meaning"]]
        # An interrupted full clip must retry beyond the automatic lookahead.
        gateway.echo = True
        by_id("coach-whole").click()
        wait_calls(page, calls, 5)
        assert [c["sentence"] for c in calls] == texts
        expect(by_id("coach-retry")).to_be_visible()
        gateway.echo = False
        by_id("coach-retry").click()
        wait_calls(page, calls, 6)
        assert calls[-1]["sentence"] == texts[-1]
        question = {
            "lesson_key": request.get(coach).json()["lesson_key"],
            "question": "Explain the example.",
            "selection": {"sentence": LESSON["examples"][0], "text": "early", "start": 14,
                          "end": 19, "example": True},
            "history": [{"question": "Why?", "answer": "Earlier."}],
        }
        answer = request.post(ask, data=question)
        assert answer.ok and answer.json()["answer"] == "这里的 early 表示时间提前。", answer.text()
        assert calls[-1]["history"] == question["history"] and calls[-1]["selection"] == question["selection"]
        gateway.echo = True
        bad = request.post(ask, data=question)
        assert bad.status == 502 and TOKEN not in bad.text()
        gateway.echo = False
        # Same segment, new neighbor changes its sense. Simultaneous lookups
        # for both halves must share the same newly generated explanation.
        source["segments"][0]["text"] = "I was running"
        source["segments"][1]["text"] = "late for another meeting."
        (root / "segments.json").write_text(json.dumps({k:v for k,v in source.items() if k != "pitch_hz"}))
        assert request.post(ask, data=question).status == 409
        before = len(calls)
        results = page.evaluate("""url => Promise.all([90,89,90].map(async id =>
          (await fetch(url.replace('/90/', '/' + id + '/'), {method:'POST'})).json()))""", coach)
        assert all(r["ai_ready"] for r in results)
        assert len(calls) == before + 1 and calls[-1]["sentence"] == "I was running late for another meeting."
        source["segments"][1]["text"] = "to catch a train."
        (root / "segments.json").write_text(json.dumps({k:v for k,v in source.items() if k != "pitch_hz"}))
        assert request.post(coach).ok and calls[-1]["sentence"] == "I was running to catch a train."
        config = request.get(api).json()
        assert request.put(api, data={**config, "language":"en"}).ok
        assert request.post(coach).ok and calls[-1]["language"] == "English"
        assert request.put(api, data=config).ok
        gateway.shutdown()
        gateway.server_close()
        page.keyboard.press("Control+1")
        page.keyboard.press("Control+3")
        expect(page.locator(".note-translation")).to_have_text(LESSON["translation"])
        expect(by_id("coach-retry")).to_be_visible()
        expect(by_id("coach-weak-forms")).to_be_visible()

    with session(driver, clips) as page:
        assert not page.request.get(page.url + "api/coach").json()["enabled"]
        page.keyboard.press("Control+3")
        expect(page.locator(".note-translation")).to_have_text(LESSON["translation"])
        expect(page.get_by_test_id("coach-section-0")).to_contain_text(LESSON["meaning"])
        expect(page.get_by_test_id("coach-whole")).to_have_count(0)
        request = page.request
        notes = page.url + "api/notes"
        audio = f"{notes}/{note['id']}/audio.wav"
        original = request.get(audio).body()
        assert original.startswith(b"RIFF") and len(original) > 44
        trash = page.url + "api/trash"
        library = request.get(notes).json()["library_key"]
        assert request.put(f"{trash}/{source['id']}", data={"library_key": library}).ok
        (item,) = request.get(trash).json()
        assert item["id"] == source["id"]
        confirmation = {"items": [{"id": item["id"], "token": item["token"]}]}
        removed = request.delete(trash, data=confirmation)
        assert removed.ok and removed.json() == {"deleted": [source["id"]]}, removed.text()
        assert request.get(trash).json() == []
        assert not root.exists() and not list(clips.rglob(".lesson-*.json"))
        assert note in request.get(notes).json()["notes"]
        assert request.get(audio).body() == original
        print("PASS opt-in, local gateway, desktop CSP, 1→2→1, manual full clip, notes, privacy, "
              "follow-up, split context, deduplication, language, disconnection, offline restart, "
              "empty Trash, preserved study note and audio")


def main():
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as driver, \
            ThreadingHTTPServer(("127.0.0.1", 0), Gateway) as server:
        server.calls = []
        server.echo = False
        Thread(target=server.serve_forever, daemon=True).start()
        try:
            verify_translation_cache(driver, Path(tmp) / "translations", server)
            server.calls.clear()
            verify(driver, Path(tmp) / "clips", server)
        finally:
            server.shutdown()


if __name__ == "__main__":
    main()
