#!/usr/bin/env python3
import datetime
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("LANES_PROOF_OUT", "target/lanes-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"
CHAT = "chat-lanes-1"
ARRIVAL = "2026-12-13T09:00:00Z"
ANCHOR_MS = int(datetime.datetime(2026, 12, 13, 9, 0, 0, tzinfo=datetime.timezone.utc).timestamp() * 1000)


def envelope(payload):
    return {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [{
        "id": CHAT,
        "title": "Lanes Proof Chat",
        "preview": "Ready when you are",
        "unread": False,
        "unread_count": 0,
        "ts": ARRIVAL,
        "folder_id": None,
        "members": [
            {"id": "synthetic-account", "name": "Synthetic User"},
            {"id": "8:orgid:sam-1", "name": "Sam Sample"},
        ],
        "muted": True,
        "pinned": True,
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
        "arrival": ARRIVAL,
        "client_message_id": None,
        "reactions": [],
        "links": [],
        "mentions_me": False,
        "mentions": [],
        "reply_to": None,
        "attachments": [],
        "pinned": False,
        "compose_time": ARRIVAL,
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


def lines_of(outbound):
    path = pathlib.Path(outbound)
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn = tmp / "syn"
        cache = tmp / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        outbound = tmp / "outbound.jsonl"
        seed(syn, cache)

        run_case("01-lanes", [{"t": 1.6, "type": "mark", "name": "synced"}], syn, cache, outbound)
        lines = lines_of(outbound)
        (OUT / "outbound.json").write_text(json.dumps(lines, indent=2))

        settings = [line for line in lines if line.get("type") == "chat_settings"]
        assert len(settings) == 1, f"The settings lane must run once on its own schedule: {lines}"
        print("PASS the chat settings lane syncs on its own schedule")

        windows = [line for line in lines if line.get("type") == "reaction_window"]
        assert windows, f"The reactions lane must sync the open chat: {lines}"
        assert all(window["chat"] == CHAT for window in windows), windows
        assert all(window["pageSize"] == 200 for window in windows), windows
        assert all(window["anchorMs"] == ANCHOR_MS for window in windows), windows
        print("PASS the reactions lane syncs the open chat from its newest message")

        chats = json.loads((pathlib.Path(cache) / "chats.json").read_text())["payload"]
        stored = next(chat for chat in chats if chat["id"] == CHAT)
        assert stored["pinned"] is True and stored["muted"] is True, stored
        print("PASS an empty server read leaves local pin and mute state untouched")

    print("ALL LANES E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
