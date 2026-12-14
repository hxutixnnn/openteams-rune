#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("EMOJI_PROOF_OUT", "target/emoji-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"
CHAT = "chat-emoji-1"


def envelope(payload):
    return {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [{
        "id": CHAT,
        "title": "Emoji Proof Chat",
        "preview": "Ready when you are",
        "unread": False,
        "unread_count": 0,
        "ts": "2026-12-13T09:00:00Z",
        "folder_id": None,
        "members": [
            {"id": "synthetic-account", "name": "Synthetic User"},
            {"id": "8:orgid:sam-1", "name": "Sam Sample"},
        ],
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
        "html": "<p>Ready when you are</p>",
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
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / f"{CHAT}.json").write_text(json.dumps(messages))
    name = "chat-" + hashlib.sha256(CHAT.encode()).hexdigest() + ".json"
    (cache_path / name).write_text(json.dumps(envelope(messages)))
    (cache_path / "chats.json").write_text(json.dumps(envelope(chats)))
    (cache_path / "folders.json").write_text(json.dumps(envelope([])))


def run_case(name, actions, syn, cache, outbound):
    keyed = [action["t"] for action in actions if action.get("key")]
    lead = max(0.0, 0.9 - min(keyed)) if keyed else 0.0
    actions = [{**action, "t": action["t"] + lead} for action in actions]
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        home = root / "home"
        dirs = root / "dirs"
        home.mkdir()
        dirs.mkdir()
        script = root / f"{name}.json"
        script.write_text(json.dumps(actions))
        env = os.environ.copy()
        env["HOME"] = str(home)
        env["RUNE_DIRS_ROOT"] = str(dirs)
        env["OPENTEAMS_RUNE_CACHE_DIR"] = str(cache)
        env["OPENTEAMS_RUNE_SYNTHETIC_TEAMS"] = str(syn)
        env["OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS"] = "50"
        env["OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND"] = str(outbound)
        snap = OUT / f"{name}.png"
        tree = OUT / f"{name}.tree.json"
        res = subprocess.run(
            [BIN, "--teams", "--no-local-server", "--scene", "session", "--settle", "--realtime",
             "--size", "1440x900", "--scale", "1", "--script", str(script),
             "--snap", str(snap), "--tree", str(tree)],
            env=env,
            text=True,
            capture_output=True,
        )
        (OUT / f"{name}.stdout.log").write_text(res.stdout)
        (OUT / f"{name}.stderr.log").write_text(res.stderr)
        if res.returncode != 0:
            print(f"FAIL {name}: exit {res.returncode}\n{res.stderr[-500:]}", file=sys.stderr)
            sys.exit(1)
        return json.loads(tree.read_text())


def keys_of(tree):
    return [e.get("key") for e in tree.get("elements", []) if e.get("key")]


def sends(outbound):
    path = pathlib.Path(outbound)
    if not path.exists():
        return []
    lines = [json.loads(line) for line in path.read_text().splitlines() if line.strip()]
    return [record for record in lines if "type" not in record]


def recent(cache):
    path = pathlib.Path(cache) / "emoji_recent.json"
    if not path.exists():
        return []
    return json.loads(path.read_text())["payload"]


def compose(text):
    return [
        {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
        {"t": 0.9, "type": "type", "text": text},
        {"t": 1.8, "type": "tap", "key": "submit", "wait_s": 10},
        {"t": 3.2, "type": "mark", "name": "sent"},
    ]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn = tmp / "syn"
        cache = tmp / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        outbound = tmp / "outbound.jsonl"
        seed(syn, cache)

        picker = run_case(
            "01-picker",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": ":sm"},
                {"t": 1.6, "type": "mark", "name": "picker"},
            ],
            syn,
            cache,
            outbound,
        )
        keys = keys_of(picker)
        assert "teams-emoji" not in keys, "The search trigger should give way to results while typing a shortcode"
        assert any(key.startswith("emoji-") for key in keys), f"Expected emoji results: {sorted(keys)[:40]}"
        print("PASS typing :sm opens the shortcode picker")

        outbound.unlink()
        run_case("02-shortcode-close", compose(":smile:"), syn, cache, outbound)
        sent = sends(outbound)
        assert len(sent) == 1 and sent[0]["text"] == "\U0001f642", f"Closing a shortcode must send its glyph: {sent}"
        print("PASS typing :smile: replaces the shortcode with its glyph before sending")

        outbound.unlink()
        run_case("03-smiley-space", compose("hi :) ok"), syn, cache, outbound)
        sent = sends(outbound)
        assert len(sent) == 1 and sent[0]["text"] == "hi \U0001f642 ok", f"A smiley before a space must become its glyph: {sent}"
        print("PASS typing a smiley then a space converts it to an emoji")

        (cache / "emoji_recent.json").write_text(json.dumps(envelope([{"key": "smirk", "uses": 5}])))
        ranked = run_case(
            "04-recent-rank",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": ":sm"},
                {"t": 1.6, "type": "mark", "name": "ranked"},
            ],
            syn,
            cache,
            outbound,
        )
        emoji_keys = [key for key in keys_of(ranked) if key.startswith("emoji-")]
        assert emoji_keys and emoji_keys[0] == "emoji-smirk", f"Recent emoji must rank first: {emoji_keys[:8]}"
        print("PASS a recently used emoji ranks first in picker results")

        mid = "msg_teams" + hashlib.sha256(f"{CHAT}\nm1".encode()).hexdigest()[:24]
        (cache / "emoji_recent.json").write_text(json.dumps(envelope([{"key": "fire", "uses": 3}])))
        quick = run_case(
            "05-quick-reactions",
            [
                {"t": 0.1, "type": "move", "key": "teams-incoming"},
                {"t": 0.3, "type": "move", "key": f"teams-react-{mid}-fire"},
                {"t": 0.5, "type": "tap", "key": f"teams-react-{mid}-fire", "wait_s": 15},
                {"t": 1.4, "type": "mark", "name": "reacted"},
            ],
            syn,
            cache,
            outbound,
        )
        assert f"teams-react-{mid}-fire" in keys_of(quick), "A used emoji must join the quick reaction strip"
        entries = recent(cache)
        assert any(entry["key"] == "fire" and entry["uses"] == 4 for entry in entries), entries
        print("PASS quick reactions are personalized and each use is persisted")

    print("ALL EMOJI E2E CHECKS PASSED (5/5)")


if __name__ == "__main__":
    main()
