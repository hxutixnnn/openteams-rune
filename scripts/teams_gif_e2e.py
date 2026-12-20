import json
import os
import pathlib
import subprocess
import sys
import tempfile
import uuid

sys.dont_write_bytecode = True
import teams_drafts_e2e as harness
from teams_formatting_e2e import A, B, Steps, digest
from teams_pin_fixtures import result, store
from teams_reports_e2e import gif_solid, read_png

OUT = pathlib.Path(os.environ.get("GIF_PROOF_OUT", "target/gif-proof"))
BASE = "https://teams.cloud.microsoft/api/mt/synthetic/beta/"
COMMAND = BASE + "commands/com.microsoft.teamspace.inputextension.giphy/execute?version=1.0"
POLICY = BASE + "users/effectivePolicies"
RED = (248, 54, 101)
BLUE = (23, 161, 222)
GIF = "https://media2.giphy.com/media/spark/giphy.gif?cid=abc&rid=giphy.gif"
TITLE = 'Spark & "glow"'
HTML = ('<p><readonly aria-label="Spark &amp; &quot;glow&quot;" contenteditable="false" '
        'itemtype="http://schema.skype.com/Giphy" title="Spark &amp; &quot;glow&quot;">'
        '<img src="https://media2.giphy.com/media/spark/giphy.gif?cid=abc&amp;rid=giphy.gif" '
        'width="96" height="64" alt="Spark &amp; &quot;glow&quot;"></readonly></p>')


def animation(syn):
    frames = [gif_solid(syn / "spark.gif", color) for color in (RED, BLUE)]
    header = frames[0][:13] + bytes(RED) + bytes(BLUE)
    loop = b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00"
    control = b"\x21\xf9\x04\x00\x14\x00\x00\x00"
    body = b"".join(control + frame[19:28] + b"\x80" + frame[13:19] + frame[29:-1] for frame in frames)
    (syn / "spark.gif").write_bytes(header + loop + body + b"\x3b")


def item(i, src=None):
    return {"composeValue": src or f"https://media.giphy.com/media/{i}/giphy.gif", "composeType": "image",
            "fieldValues": [{"fieldName": name, "fieldValue": value} for name, value in (
                ("image", f"https://media1.giphy.com/media/{i}/100.gif"),
                ("title", TITLE if i == 0 else f"Glow {i}"), ("width", "96"), ("height", "64"))]}


def seed(syn, cache, name):
    harness.seed(syn, cache)
    rating = {"strict": "Strict", "open": "NoRestriction", "unknown": "FutureRating"}.get(name, "Moderate")
    value = {"allowGiphy": name != "off", "giphyRatingType": rating, "allowGiphyDisplay": name != "hidden"}
    policy = {"teamsMessagingPolicy": {"resultCode": "Success", "value": value}}
    if name == "missing":
        policy = {"teamsMeetingPolicy": {"value": {"allowGiphy": True}}}
    result(syn, "gif_policy", policy, 403 if name == "denied" else 206 if name == "strict" else 200)
    trend = [item(0, GIF)] + [item(i) for i in range(1, 27)]
    if name == "unsafe":
        trend = [item(1, url) for url in ("https://media.giphy.com.evil.example/a.gif", "https://media.giphy.com@evil.example/a.gif",
                                         "http://media.giphy.com/a.gif", "https://us-api.asm.skype.com/a.gif",
                                         "https://media.giphy.com:9000/a.gif", "file:///tmp/a.gif")]
        trend.extend([item(0, GIF), item(0, GIF), {"composeValue": GIF}])
    result(syn, "gif_trending", {"result": trend}, 503 if name == "error" else 200)
    result(syn, "gif_search", {"result": [] if name == "empty" else [item(0, GIF)]})
    animation(syn)
    media = {f"https://media1.giphy.com/media/{i}/100.webp": "spark.gif" for i in range(27)}
    media[GIF] = "spark.gif"
    store(syn / "media.json", media)
    if name in ("received", "hidden"):
        message = {"id": "1234", "from": {"mri": "8:orgid:sam-1"}, "imDisplayName": "Sam Sample",
                   "content": '<p>Incoming spark</p><p><readonly itemtype="http://schema.skype.com/Giphy">'
                              '<img alt="Incoming" src="https://media2.giphy.com/media/spark/giphy.gif?cid=abc&amp;rid=giphy.gif">'
                              '</readonly></p>', "messageType": "RichText/Html", "originalArrivalTime": "1797153600000"}
        store(syn / "messages" / f"{A}.json", {"messages": [message]})


def steps_for(name):
    steps = Steps()
    if name not in ("off", "hidden", "missing", "denied", "received"):
        steps.tap("teams-gif", .64)
        if name in ("search", "caption", "empty"):
            steps.click("gif-search")
            steps.type("  SPark  ")
            steps.t += .60
        if name == "scroll":
            steps.add("wheel", .6, x=710, y=478, dy=-360, precise=True)
        if name == "dismiss":
            steps.tap("gif-close")
        if name == "error":
            steps.tap("gif-retry")
        if name in ("pick", "caption", "remove", "send", "switch", "retry"):
            steps.tap("gif-result-0", .5)
            if name == "remove":
                steps.tap("gif-remove")
            if name == "switch":
                steps.select_chat(B)
                steps.click()
                steps.type("Other chat")
                steps.send()
                steps.select_chat(A)
            if name == "caption":
                steps.click()
                steps.type("Take a look")
            if name not in ("remove", "pick"):
                steps.send()
    steps.t += .45
    steps.add("mark", name=name)
    return steps.actions


def check_requests(name, events):
    policy, = [e for e in events if e.get("type") == "gif_policy"]
    token = policy["headers"]["x-ms-session-id"]
    assert uuid.UUID(token).version == 4, policy
    shared = {"x-ms-client-type": "web", "x-ms-client-version": "1415/26113008715", "x-ms-session-id": token,
              "x-ms-request-id": "", "x-ms-object-id": "", "x-ms-client-caller": "", "Content-Type": "application/json;charset=UTF-8"}
    assert policy == {"type": "gif_policy", "method": "POST", "url": POLICY, "body": ["teamsMessagingPolicy"],
                      "headers": {**shared, "Accept": "application/json", "x-ms-fetch-reason": "AppStart",
                                  "X-MS-Migration": "True", "X-Ms-Test-User": "False"}}, policy
    reads = [e for e in events if e.get("type") in ("gif_search", "gif_trending")]
    queries = [] if name in ("off", "hidden", "missing", "denied", "received") else [""]
    if name in ("search", "caption", "empty"):
        queries.append("spark")
    if name == "error":
        queries.append("")
    assert len(reads) == len(queries), reads
    for event, query in zip(reads, queries):
        rating = {"strict": "y", "unknown": "y", "open": "pg-13"}.get(name, "g")
        assert event["url"] == COMMAND and event["method"] == "POST" and event["headers"] == shared, event
        assert event["body"][:3] == [{"name": "query", "value": query}, {"name": "rating", "value": rating},
                                     {"name": "limit", "value": "27"}], event
        assert len(event["body"]) == 4 and event["body"][3]["name"] == "lang" and event["body"][3]["value"], event
    assert not any(e.get("type") in ("media_create", "media_upload", "media_discovery") for e in events)
    sends = [e["body"] for e in events if e.get("messageType")]
    if name == "switch":
        assert len(sends) == 2 and sends[0]["conversationid"] == B and sends[0]["content"] == "Other chat", sends
        sends = sends[1:]
    if name in ("send", "caption", "switch", "retry"):
        sent, = sends
        assert sent["conversationid"] == A and sent["messagetype"] == "RichText/Html", sent
        assert sent["content"] == ("<p>Take a look</p>" if name == "caption" else "") + HTML, sent
        assert sent["amsreferences"] == [] and sent["properties"]["files"] == "[]", sent
    else:
        assert not sends, sends


def check_frames(frames):
    seen = set()
    for f in sorted(frames.glob("frame_*.png")):
        _, _, channels, rows = read_png(f)
        for color in (RED, BLUE):
            pixel = bytes(color) + (b"\xff" if channels == 4 else b"")
            if sum(row.count(pixel) for row in rows) > 250:
                seen.add(color)
                (OUT / ("received-red.png" if color == RED else "received-blue.png")).write_bytes(f.read_bytes())
        if len(seen) == 2:
            break
    assert seen == {RED, BLUE}, (seen, list(frames.glob("*.png")))


def run(name):
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, home, dirs = (root / k for k in ("server", "cache", "home", "dirs"))
        for path in (cache, home, dirs):
            path.mkdir()
        seed(syn, cache, name)
        wire, tree = OUT / f"{name}.jsonl", OUT / f"{name}.tree.json"
        wire.write_text("")
        script = root / "script.json"
        store(script, steps_for(name))
        env = dict(os.environ, HOME=str(home), RUNE_DIRS_ROOT=str(dirs), OPENTEAMS_RUNE_CACHE_DIR=str(cache),
                   OPENTEAMS_RUNE_SYNTHETIC_TEAMS=str(syn), OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND=str(wire),
                   OPENTEAMS_RUNE_SYNTHETIC_ENVELOPE="1", OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS="40")
        if name == "retry":
            env.update(OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL="offline|1", OPENTEAMS_RUNE_SYNTHETIC_OUTBOX_BACKOFF_MS="100")
        args = [harness.BIN, "--teams", "--no-local-server", "--scene", "session", "--realtime", "--size", "1440x900",
                "--scale", "1", "--teams-media-dir", str(syn), "--script", str(script), "--tree", str(tree)]
        if name == "received":
            args += ["--out", str(root / "frames"), "--start", "1.2", "--fps", "10", "--frames", "10"]
        else:
            args += ["--settle", "--snap", str(OUT / f"{name}.png")]
        with (OUT / f"{name}.log").open("w") as log:
            subprocess.run(args, env=env, stdout=log, stderr=log, timeout=55, check=True)
        view = json.loads(tree.read_text())
        keys = harness.keys_of(view)
        text = harness.all_text(view)
        check_requests(name, [json.loads(line) for line in wire.read_text().splitlines()])
        if name in ("off", "denied", "missing", "hidden"):
            assert "teams-gif" not in keys and not any(k.startswith("teams-gif-msg_") for k in keys), keys
            assert not (cache / "images" / digest(GIF)).exists()
        elif name == "received":
            assert "Incoming spark" in text and any(k.startswith("teams-gif-msg_") for k in keys), text
            check_frames(root / "frames")
        elif name in ("trending", "strict", "open", "unknown", "scroll", "unsafe"):
            assert "Trending" in text and "Powered by GIPHY" in text, text
            boxes = {e.get("key"): e["rect"] for e in view["elements"] if e.get("rect")}
            _, top, _, h = boxes["gif-card"]
            _, y, _, height = boxes["gif-results"]
            assert top < y and y + height <= top + h, (top, h, y, height)
            assert (cache / "images" / digest("https://media1.giphy.com/media/0/100.webp")).is_file(), keys
            assert (cache / "images" / digest("https://media1.giphy.com/media/6/100.webp")).is_file() == (name == "scroll"), keys
            if name == "unsafe":
                assert {k for k in keys if k.startswith("gif-result-")} == {"gif-result-0"}
        elif name == "error":
            assert "Could not load GIFs." in text and "gif-retry" in keys
        elif name == "empty":
            assert "No GIFs found" in text and "gif-result-0" not in keys
        elif name == "search":
            assert "Search results" in text and "gif-result-0" in keys and "gif-result-1" not in keys
        else:
            assert "gif-card" not in keys and ("gif-draft" in keys) == (name == "pick"), text
            if name == "pick":
                assert TITLE in text and "gif-remove" in keys
            if name in ("send", "caption", "switch", "retry"):
                assert any(k.startswith("teams-gif-msg_") for k in keys) and "Sent" in text, text
                assert (cache / "images" / digest(GIF)).is_file()
        print(f"PASS {name}: GIFs", flush=True)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    cases = ["trending", "search", "scroll", "pick", "send", "received", "caption", "remove", "switch", "retry",
             "off", "denied", "missing", "hidden", "strict", "open", "unknown", "unsafe", "dismiss", "empty", "error"]
    for case in cases:
        run(case)
    print(f"ALL GIF E2E CHECKS PASSED ({len(cases)}/{len(cases)})")
