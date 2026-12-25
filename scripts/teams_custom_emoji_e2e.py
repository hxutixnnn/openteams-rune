import base64
import hashlib
import json
import math
import os
import pathlib
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
import teams_batch2_fixtures as fx
from teams_reports_e2e import png_solid, read_png

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("CUSTOM_EMOJI_PROOF_OUT", "target/custom-emoji-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"
CHAT = "chat-custom-emoji-1"
URL = "https://statics.teams.cdn.office.net/openteams/org-wave.png"
BLOCKED_URL = "https://example.com/org-wave.png"
RGB = (12, 34, 56)
FALLBACK_URL = "https://statics.teams.cdn.office.net/evergreen-assets/personal-expressions/v2/assets/emoticons/fire/default/40_f.png"
FALLBACK_RGB = (200, 100, 50)


def envelope(payload):
    return {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}


def custom_name(url):
    value = 0xCBF29CE484222325
    for byte in url.encode():
        value ^= byte
        value = (value * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return f"x{value:016x}"


def count_region(path, rect, rgb):
    width, height, channels, rows = read_png(path)
    x, y, w, h = rect
    left, top = max(0, int(x)), max(0, int(y))
    right, bottom = min(width, math.ceil(x + w)), min(height, math.ceil(y + h))
    found = 0
    for yy in range(top, bottom):
        row = rows[yy]
        for xx in range(left, right):
            at = xx * channels
            if all(abs(row[at + i] - rgb[i]) <= 8 for i in range(3)):
                found += 1
    return found


def seed(cache, html):
    cache.mkdir(parents=True, exist_ok=True)
    chats = [{
        "id": CHAT,
        "title": "Custom Emoji Proof",
        "preview": "Before after",
        "unread": False,
        "unread_count": 0,
        "ts": "2026-12-13T09:00:00Z",
        "folder_id": None,
        "members": [{"id": "8:orgid:sam-1", "name": "Sam Sample"}],
        "muted": False,
        "pinned": False,
        "thread_type": "chat",
        "team_name": "",
        "last_id": "m1",
        "last_sender": "Sam Sample",
    }]
    messages = [{
        "id": "m1",
        "chat_id": CHAT,
        "sender_name": "Sam Sample",
        "sender_id": "8:orgid:sam-1",
        "html": html,
        "arrival": "2026-12-13T09:00:00Z",
        "client_message_id": None,
        "reactions": [],
        "links": [],
        "mentions_me": False,
        "mentions": [],
        "reply_to": None,
        "attachments": [],
        "pinned": False,
        "compose_time": "2026-12-13T09:00:00Z",
        "properties": None,
    }]
    (cache / "chats.json").write_text(json.dumps(envelope(chats)))
    (cache / "folders.json").write_text(json.dumps(envelope([])))
    name = "chat-" + hashlib.sha256(CHAT.encode()).hexdigest() + ".json"
    (cache / name).write_text(json.dumps(envelope(messages)))


def run_case(name, html, media_url):
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        cache, media, home, dirs = (root / part for part in ("cache", "media", "home", "dirs"))
        for path in (home, dirs):
            path.mkdir()
        seed(cache, html)
        media.mkdir()
        source = png_solid(media / "org.png", RGB, 64, 64)
        png_solid(media / "fallback.png", FALLBACK_RGB, 64, 64)
        (media / "media.json").write_text(json.dumps({media_url: "org.png", FALLBACK_URL: "fallback.png"}))
        script = root / "script.json"
        script.write_text(json.dumps([{"t": 0.8, "type": "mark", "name": "loaded"}]))
        outbound = root / "outbound.jsonl"
        snap = OUT / f"{name}.png"
        tree_path = OUT / f"{name}.tree.json"
        env = os.environ.copy()
        env.update({
            "HOME": str(home),
            "RUNE_DIRS_ROOT": str(dirs),
            "OPENTEAMS_RUNE_CACHE_DIR": str(cache),
            "OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND": str(outbound),
            "TZ": "UTC",
        })
        result = subprocess.run([
            BIN, "--teams", "--no-local-server", "--scene", "session", "--settle", "--realtime",
            "--size", "1440x900", "--scale", "1", "--teams-media-dir", str(media),
            "--script", str(script), "--snap", str(snap), "--tree", str(tree_path),
        ], env=env, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=90)
        (OUT / f"{name}.log").write_text(result.stdout)
        if result.returncode != 0:
            raise AssertionError(f"{name}: exit {result.returncode}\n{result.stdout[-1600:]}")
        tree = json.loads(tree_path.read_text())
        region = next(e["rect"] for e in tree.get("elements", []) if e.get("key") == "teams-incoming")
        cached_path = cache / "images" / hashlib.sha256(media_url.encode()).hexdigest()
        cached = cached_path.read_bytes() if cached_path.exists() else None
        events = [json.loads(line) for line in outbound.read_text().splitlines() if line.strip()] if outbound.exists() else []
        return {
            "pixels": count_region(snap, region, RGB),
            "fallback_pixels": count_region(snap, region, FALLBACK_RGB),
            "cached": cached == source,
            "cache_present": cached_path.exists(),
            "events": events,
            "keys": {e.get("key") for e in tree.get("elements", []) if e.get("key")},
            "text": " ".join((e.get("text") or "") for e in tree.get("elements", [])).replace("\u2066", "").replace("\u2069", ""),
        }


GRAPH_BASE = "https://graph.microsoft.com/beta/teamwork/messaging/customEmojis"
GRAPH_VALUE = GRAPH_BASE + "/party-parrot/$value"
THUMB_URL = "https://statics.teams.cdn.office.net/openteams/custom-emoji/party-parrot.png"
MEDIA = "https://example.asyncgw.teams.microsoft.com"
VIEW = "https://example-api.asm.skype.com"
EMOJI_CHAT = "chat-custom-graph"


def synthetic_fixture(root, with_upload=False):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(EMOJI_CHAT, "Custom Emoji Graph", last="m1")]
    messages = {EMOJI_CHAT: [fx.message(EMOJI_CHAT, "m1", fx.SAM, "Sam Sample", "<p>Ship it!</p>")]}
    fx.seed(syn, cache, chats, messages)
    png = png_solid(root / "org.png", RGB, 64, 64)
    (syn / "graph-custom-emojis.json").write_text(json.dumps({"status": 200, "body": {"value": [
        {"id": "emoji-id-1", "displayName": "party-parrot", "contentType": "image/png"},
    ]}}))
    (syn / "graph-custom-emoji-value.json").write_text(json.dumps({
        "status": 200, "contentType": "image/png", "base64": base64.b64encode(png).decode(),
    }))
    (syn / "graph-custom-reaction.json").write_text(json.dumps({"status": 204, "body": None}))
    if with_upload:
        (syn / "upload.json").write_text(json.dumps({
            "regionGtms": {"ams": VIEW + "/", "amsV2": MEDIA + "/"},
            "delayMs": 0,
            "objects": [{"id": "emoji-send-id", "status": 201}],
            "availability": {}, "files": [], "invite": {"value": []},
        }))
    (cache / "emoji_recent.json").write_text(json.dumps(envelope([{"key": "party-parrot", "uses": 1}])))
    return syn, cache, outbound, png


def synthetic_cases():
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound, png = synthetic_fixture(root, with_upload=True)
        outbound.write_text("")
        tree = fx.run_case(
            "05-graph-picker",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": ":par", "every": 0.02},
                {"t": 2.2, "type": "mark", "name": "picker"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "emoji-custom-party-parrot" in keys, sorted(k for k in keys if "emoji" in k)
        assert "teams-custom-emoji-face-party-parrot" in keys, sorted(k for k in keys if "custom" in k)
        calls = fx.graph_calls(outbound)
        assert [(c["method"], c["url"], c["authorization"]) for c in calls] == [
            ("GET", GRAPH_BASE, "Bearer synthetic-graph"),
            ("GET", GRAPH_VALUE, "Bearer synthetic-graph"),
        ], calls
        cached = cache / "images" / hashlib.sha256(THUMB_URL.encode()).hexdigest()
        assert cached.read_bytes() == png, "cached custom emoji thumbnail bytes must match the Graph image"
        print("PASS tenant custom emoji picker loads paged catalog, fetches exact PNG bytes and caches its thumbnail", flush=True)

        outbound.write_text("")
        tree = fx.run_case(
            "06-graph-send-image",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": ":par", "every": 0.02},
                {"t": 1.8, "type": "tap", "key": "emoji-custom-party-parrot", "wait_s": 10},
                {"t": 2.9, "type": "tap", "key": "submit", "wait_s": 10},
                {"t": 4.2, "type": "mark", "name": "sent"},
            ],
            syn, cache, outbound, OUT,
        )
        events = [row for row in fx.records(outbound) if row.get("type") not in ("chat_settings", "reaction_window", "graph")]
        assert [row.get("type") for row in events[:3]] == ["media_discovery", "media_create", "media_upload"], events
        upload = events[2]
        assert upload["method"] == "PUT" and upload["bytes"] == len(png) and upload["sha256"] == hashlib.sha256(png).hexdigest(), upload
        sent = events[-1]
        url = VIEW + "/v1/objects/emoji-send-id/views/imgo"
        assert sent["chat"] == EMOJI_CHAT and sent["messageType"] == "RichText/Html", sent
        assert f'<img id="emoji-send-id" itemid="emoji-send-id" href="{url}" target-src="{url}" src="{url}" itemtype="http://schema.skype.com/AMSImage">' in sent["content"], sent
        assert "teams-attachment-0" not in fx.keys_of(tree), "attachment chip clears after send"
        print("PASS choosing a custom emoji attaches its downloaded PNG and sends it explicitly as an image", flush=True)

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound, _ = synthetic_fixture(root)
        outbound.write_text("")
        mid = fx.mid(EMOJI_CHAT, "m1")
        tree = fx.run_case(
            "07-graph-reaction",
            [
                {"t": 0.3, "type": "move", "key": "teams-incoming"},
                {"t": 0.5, "type": "move", "key": f"teams-react-{mid}-party-parrot"},
                {"t": 0.8, "type": "tap", "key": f"teams-react-{mid}-party-parrot", "wait_s": 10},
                {"t": 1.6, "type": "mark", "name": "added"},
                {"t": 2.0, "type": "tap", "key": f"teams-pill-{mid}-party-parrot", "wait_s": 10},
                {"t": 2.8, "type": "mark", "name": "removed"},
            ],
            syn, cache, outbound, OUT,
        )
        calls = [c for c in fx.graph_calls(outbound) if c["url"].endswith(("setReaction", "unsetReaction"))]
        expected_body = {"reactionType": "custom", "displayName": "party-parrot", "reactionId": "emoji-id-1"}
        assert [(c["method"], c["url"], c["body"], c["authorization"]) for c in calls] == [
            ("POST", f"https://graph.microsoft.com/beta/chats/{EMOJI_CHAT}/messages/m1/setReaction", expected_body, "Bearer synthetic-graph"),
            ("POST", f"https://graph.microsoft.com/beta/chats/{EMOJI_CHAT}/messages/m1/unsetReaction", expected_body, "Bearer synthetic-graph"),
        ], calls
        assert f"teams-pill-{mid}-party-parrot" not in fx.keys_of(tree)
        print("PASS custom emoji reactions use Graph setReaction and unsetReaction with service identity", flush=True)


def main():
    if pathlib.Path(BIN).parent.name != "debug":
        raise SystemExit("CUSTOM_EMOJI_PROOF requires a debug binary so media stays synthetic")
    OUT.mkdir(parents=True, exist_ok=True)
    failures = []

    def check(name, ok, detail):
        print(f"PASS {name}" if ok else f"FAIL {name}: {detail}", flush=True)
        if not ok:
            failures.append(name)

    mixed = run_case("01-inline", f'<p>Before <img itemtype="http://schema.skype.com/Emoji" src="{URL}" alt="Org wave"> after</p>', URL)
    check("allowlisted inline custom emoji renders and caches", mixed["pixels"] > 0 and mixed["cached"] and not mixed["events"] and "Before" in mixed["text"] and "after" in mixed["text"], mixed)

    solo = run_case("02-jumbo", f'<p><img itemtype="http://schema.skype.com/Emoji" src="{URL}" alt="Org wave"></p>', URL)
    mid = "msg_teams" + hashlib.sha256(f"{CHAT}\nm1".encode()).hexdigest()[:24]
    item = f"teams-jumbo-item-{mid}-0"
    glyph = f"teams-jumbo-glyph-{mid}-0"
    check("emoji-only custom image keeps its jumbo picture", solo["pixels"] > 0 and solo["cached"] and item in solo["keys"] and not solo["events"], solo)

    blocked = run_case("03-blocked-host", f'<p>Before <img itemtype="http://schema.skype.com/Emoji" src="{BLOCKED_URL}" alt="Org wave"> after</p>', BLOCKED_URL)
    shortcode = f":{custom_name(BLOCKED_URL)}:"
    check("blocked host is not fetched and leaves shortcode text", blocked["pixels"] == 0 and not blocked["cache_present"] and shortcode in blocked["text"] and not blocked["events"], blocked)

    blocked_solo = run_case("04-blocked-jumbo", f'<p><img itemtype="http://schema.skype.com/Emoji" src="{BLOCKED_URL}" alt="🔥"></p>', BLOCKED_URL)
    check("blocked emoji-only image keeps its old fallback without a custom fetch", blocked_solo["pixels"] == 0 and blocked_solo["fallback_pixels"] > 0 and not blocked_solo["cache_present"] and item in blocked_solo["keys"] and glyph not in blocked_solo["keys"] and not blocked_solo["events"], blocked_solo)

    if failures:
        print(f"CUSTOM EMOJI E2E CHECKS FAILED ({len(failures)}/4): {', '.join(failures)}", file=sys.stderr)
        sys.exit(1)
    synthetic_cases()
    print("ALL CUSTOM EMOJI E2E CHECKS PASSED (7/7)")


if __name__ == "__main__":
    main()
