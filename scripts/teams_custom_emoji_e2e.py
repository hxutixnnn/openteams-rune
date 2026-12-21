import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from teams_reports_e2e import count_rgb, png_solid

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("CUSTOM_EMOJI_PROOF_OUT", "target/custom-emoji-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"
CHAT = "chat-custom-emoji-1"
URL = "https://statics.teams.cdn.office.net/openteams/org-wave.png"
BLOCKED_URL = "https://example.com/org-wave.png"
RGB = (12, 34, 56)


def envelope(payload):
    return {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}


def custom_name(url):
    value = 0xCBF29CE484222325
    for byte in url.encode():
        value ^= byte
        value = (value * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return f"x{value:016x}"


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
        (media / "media.json").write_text(json.dumps({media_url: "org.png"}))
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
        cached_path = cache / "images" / hashlib.sha256(media_url.encode()).hexdigest()
        cached = cached_path.read_bytes() if cached_path.exists() else None
        events = [json.loads(line) for line in outbound.read_text().splitlines() if line.strip()] if outbound.exists() else []
        return {
            "pixels": count_rgb(snap, RGB, tolerance=8),
            "cached": cached == source,
            "cache_present": cached_path.exists(),
            "events": events,
            "keys": {e.get("key") for e in tree.get("elements", []) if e.get("key")},
            "text": " ".join((e.get("text") or "") for e in tree.get("elements", [])).replace("\u2066", "").replace("\u2069", ""),
        }


def main():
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
    check("emoji-only custom image keeps its jumbo picture", solo["pixels"] > 0 and solo["cached"] and item in solo["keys"] and not solo["events"], solo)

    blocked = run_case("03-blocked-host", f'<p>Before <img itemtype="http://schema.skype.com/Emoji" src="{BLOCKED_URL}" alt="Org wave"> after</p>', BLOCKED_URL)
    shortcode = f":{custom_name(BLOCKED_URL)}:"
    check("blocked host is not fetched and leaves shortcode text", blocked["pixels"] == 0 and not blocked["cache_present"] and shortcode in blocked["text"] and not blocked["events"], blocked)

    if failures:
        print(f"CUSTOM EMOJI E2E CHECKS FAILED ({len(failures)}/3): {', '.join(failures)}", file=sys.stderr)
        sys.exit(1)
    print("ALL CUSTOM EMOJI E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
