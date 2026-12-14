#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("UNREAD_PROOF_OUT", "target/unread-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [
        {
            "id": "chat-unread-1",
            "title": "Read Chat",
            "preview": "All caught up",
            "unread": False,
            "unread_count": 0,
            "ts": "2026-12-13T09:05:00Z",
            "folder_id": None,
            "members": [
                {"id": ACCOUNT, "name": "Synthetic User"},
                {"id": "8:orgid:sam-1", "name": "Sam Sample"},
            ],
            "muted": False,
            "thread_type": "chat",
            "team_name": "",
            "last_id": "m1",
            "last_sender": "Sam Sample",
        },
        {
            "id": "chat-unread-2",
            "title": "Urgent Unread Chat",
            "preview": "Please review PR",
            "unread": True,
            "unread_count": 3,
            "ts": "2026-12-13T09:04:00Z",
            "folder_id": None,
            "members": [
                {"id": ACCOUNT, "name": "Synthetic User"},
                {"id": "8:orgid:alex-2", "name": "Alex Rivera"},
            ],
            "muted": False,
            "thread_type": "chat",
            "team_name": "",
            "last_id": "m2",
            "last_sender": "Alex Rivera",
        },
    ]
    msgs_1 = [{
        "id": "m1",
        "chat_id": "chat-unread-1",
        "sender_name": "Sam Sample",
        "sender_id": "8:orgid:sam-1",
        "html": "<p>All caught up</p>",
        "arrival": "2026-12-13T09:05:00Z",
        "client_message_id": None,
        "reactions": [],
        "links": [],
        "mentions_me": False,
        "mentions": [],
        "reply_to": None,
        "attachments": [],
        "pinned": False,
        "compose_time": "2026-12-13T09:05:00Z",
        "properties": None,
    }]
    msgs_2 = [{
        "id": "m2",
        "chat_id": "chat-unread-2",
        "sender_name": "Alex Rivera",
        "sender_id": "8:orgid:alex-2",
        "html": "<p>Please review PR</p>",
        "arrival": "2026-12-13T09:04:00Z",
        "client_message_id": None,
        "reactions": [],
        "links": [],
        "mentions_me": False,
        "mentions": [],
        "reply_to": None,
        "attachments": [],
        "pinned": False,
        "compose_time": "2026-12-13T09:04:00Z",
        "properties": None,
    }]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / "chat-unread-1.json").write_text(json.dumps(msgs_1))
    (dir_path / "messages" / "chat-unread-2.json").write_text(json.dumps(msgs_2))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    for cid, msgs in [("chat-unread-1", msgs_1), ("chat-unread-2", msgs_2)]:
        name = "chat-" + hashlib.sha256(cid.encode()).hexdigest() + ".json"
        (cache_path / name).write_text(json.dumps(envelope(msgs)))
    (cache_path / "chats.json").write_text(json.dumps(envelope(chats)))
    (cache_path / "folders.json").write_text(json.dumps(envelope([])))


def run_case(name, actions, syn, cache):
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
    return {e.get("key") for e in tree.get("elements", []) if e.get("key")}


def all_text(tree):
    return " ".join((e.get("text") or "") for e in tree.get("elements", []))


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn = tmp / "syn"
        cache = tmp / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        seed(syn, cache)

        sid1 = f"ses_teams{hashlib.sha256(b'chat-unread-1').hexdigest()[:24]}"
        sid2 = f"ses_teams{hashlib.sha256(b'chat-unread-2').hexdigest()[:24]}"

        t_init = run_case(
            "01-unread-badge-and-filter",
            [
                {"t": 0.5, "type": "tap", "key": "teams-unread-filter", "wait_s": 10},
                {"t": 1.1, "type": "mark", "name": "filtered"},
            ],
            syn,
            cache,
        )
        k_init = keys_of(t_init)
        assert f"teams-unread-badge-{sid2}" in k_init, f"Expected unread badge on {sid2}: {sorted(k for k in k_init if 'unread' in k or 'ib-' in k)}"
        assert f"teams-unread-badge-{sid1}" not in k_init, "Read chat should not have unread badge"
        assert f"ib-{sid2}" in k_init and f"ib-{sid1}" not in k_init, "Unread filter should show only unread chat"
        print("PASS unread badge renders on unread chat and Unread filter narrows sidebar")

        t_open = run_case(
            "02-open-clears-unread",
            [
                {"t": 0.5, "type": "tap", "key": "teams-jump-unread", "wait_s": 10},
                {"t": 1.2, "type": "mark", "name": "opened"},
            ],
            syn,
            cache,
        )
        k_open = keys_of(t_open)
        assert f"teams-unread-badge-{sid2}" not in k_open, "Opening unread chat should clear its badge"
        assert "Please review PR" in all_text(t_open), "Jump to unread should open the unread chat"
        print("PASS opening/jumping to unread chat clears its unread badge")

        t_restore = run_case(
            "03-mark-as-unread-restores-badge",
            [
                {"t": 0.5, "type": "tap", "key": "teams-jump-unread", "wait_s": 10},
                {"t": 1.1, "type": "tap", "key": "teams-toggle-unread", "wait_s": 10},
                {"t": 1.6, "type": "mark", "name": "restored"},
            ],
            syn,
            cache,
        )
        k_restore = keys_of(t_restore)
        assert f"teams-unread-badge-{sid2}" in k_restore, "Mark as unread should restore unread badge"
        print("PASS Mark as unread restores unread badge cleanly")

    print("ALL UNREAD E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
