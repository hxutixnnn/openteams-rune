#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("UNREAD_DIVIDER_PROOF_OUT", "target/unread-divider-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [
        {
            "id": "chat-udiv-1",
            "title": "Unread Divider Chat",
            "preview": "Second unread message",
            "unread": True,
            "unread_count": 2,
            "ts": "2026-12-13T12:03:00Z",
            "folder_id": None,
            "members": [
                {"id": ACCOUNT, "name": "Synthetic User"},
                {"id": "8:orgid:sam-1", "name": "Sam Sample"},
            ],
            "muted": False,
            "pinned": False,
            "thread_type": "chat",
            "team_name": "",
            "last_id": "m3",
            "last_sender": "Sam Sample",
        },
    ]
    msgs = [
        {
            "id": "m1",
            "chat_id": "chat-udiv-1",
            "sender_name": "Sam Sample",
            "sender_id": "8:orgid:sam-1",
            "html": "<p>Already read message</p>",
            "arrival": "2026-12-13T12:00:00Z",
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "delivery": "",
            "compose_time": "2026-12-13T12:00:00Z",
            "properties": None,
        },
        {
            "id": "m2",
            "chat_id": "chat-udiv-1",
            "sender_name": "Sam Sample",
            "sender_id": "8:orgid:sam-1",
            "html": "<p>First unread message</p>",
            "arrival": "2026-12-13T12:02:00Z",
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "delivery": "",
            "compose_time": "2026-12-13T12:02:00Z",
            "properties": None,
        },
        {
            "id": "m3",
            "chat_id": "chat-udiv-1",
            "sender_name": "Sam Sample",
            "sender_id": "8:orgid:sam-1",
            "html": "<p>Second unread message</p>",
            "arrival": "2026-12-13T12:03:00Z",
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "delivery": "",
            "compose_time": "2026-12-13T12:03:00Z",
            "properties": None,
        },
    ]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / "chat-udiv-1.json").write_text(json.dumps(msgs))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    name = "chat-" + hashlib.sha256(b"chat-udiv-1").hexdigest() + ".json"
    (cache_path / name).write_text(json.dumps(envelope(msgs)))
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
        env["OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND"] = str(outbound)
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


def unread_dividers(tree):
    return [e.get("key") for e in tree.get("elements", []) if (e.get("key") or "").startswith("teams-unread-divider-")]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn = tmp / "syn"
        cache = tmp / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        outbound = tmp / "outbound.jsonl"
        seed(syn, cache)

        t_init = run_case("01-unread-divider-visible", [{"t": 0.6, "type": "mark", "name": "init"}], syn, cache, outbound)
        divs = unread_dividers(t_init)
        assert any(k != "teams-unread-divider-pill" for k in divs), f"Expected unread divider in transcript, got: {divs}"
        assert "teams-unread-divider-pill" in divs, f"Expected New pill button in unread divider, got: {divs}"
        print(f"PASS unread chat renders New unread divider above first unread message ({divs})")

        t_dismissed = run_case(
            "02-unread-divider-dismissed",
            [
                {"t": 0.6, "type": "tap", "key": "teams-unread-divider-pill", "wait_s": 10},
                {"t": 1.2, "type": "mark", "name": "read"},
            ],
            syn,
            cache,
            outbound,
        )
        assert not unread_dividers(t_dismissed), f"Unread divider should clear when marked read: {unread_dividers(t_dismissed)}"
        print("PASS clicking New pill marks chat read and clears unread divider")

        t_reopened = run_case(
            "03-mark-unread-restores-divider",
            [
                {"t": 0.6, "type": "tap", "key": "teams-unread-divider-pill", "wait_s": 10},
                {"t": 1.1, "type": "tap", "key": "teams-toggle-unread", "wait_s": 10},
                {"t": 1.6, "type": "mark", "name": "reunread"},
            ],
            syn,
            cache,
            outbound,
        )
        divs_after = unread_dividers(t_reopened)
        assert "teams-unread-divider-pill" in divs_after, f"Mark as unread should restore unread divider: {divs_after}"
        print("PASS Mark as unread restores New unread divider cleanly")

    print("ALL UNREAD DIVIDER E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
