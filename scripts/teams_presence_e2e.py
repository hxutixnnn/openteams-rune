#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("PRESENCE_PROOF_OUT", "target/presence-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [
        {
            "id": "chat-pres-1",
            "title": "Sam Sample",
            "preview": "Working on the update",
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
            "presence": "Available",
            "typing": "Sam Sample",
        },
        {
            "id": "chat-pres-2",
            "title": "Alex Rivera",
            "preview": "In a meeting",
            "unread": False,
            "unread_count": 0,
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
            "presence": "Busy",
            "typing": None,
        },
        {
            "id": "chat-pres-3",
            "title": "Jordan Lee",
            "preview": "Stepped away",
            "unread": False,
            "unread_count": 0,
            "ts": "2026-12-13T09:03:00Z",
            "folder_id": None,
            "members": [
                {"id": ACCOUNT, "name": "Synthetic User"},
                {"id": "8:orgid:jordan-3", "name": "Jordan Lee"},
            ],
            "muted": False,
            "thread_type": "chat",
            "team_name": "",
            "last_id": "m3",
            "last_sender": "Jordan Lee",
            "presence": "Away",
            "typing": None,
        },
    ]
    msgs_1 = [{
        "id": "m1", "chat_id": "chat-pres-1", "sender_name": "Sam Sample", "sender_id": "8:orgid:sam-1",
        "html": "<p>Working on the update</p>", "arrival": "2026-12-13T09:05:00Z",
        "client_message_id": None, "reactions": [], "links": [], "mentions_me": False,
        "mentions": [], "reply_to": None, "attachments": [], "pinned": False,
        "compose_time": "2026-12-13T09:05:00Z", "properties": None,
    }]
    msgs_2 = [{
        "id": "m2", "chat_id": "chat-pres-2", "sender_name": "Alex Rivera", "sender_id": "8:orgid:alex-2",
        "html": "<p>In a meeting</p>", "arrival": "2026-12-13T09:04:00Z",
        "client_message_id": None, "reactions": [], "links": [], "mentions_me": False,
        "mentions": [], "reply_to": None, "attachments": [], "pinned": False,
        "compose_time": "2026-12-13T09:04:00Z", "properties": None,
    }]
    msgs_3 = [{
        "id": "m3", "chat_id": "chat-pres-3", "sender_name": "Jordan Lee", "sender_id": "8:orgid:jordan-3",
        "html": "<p>Stepped away</p>", "arrival": "2026-12-13T09:03:00Z",
        "client_message_id": None, "reactions": [], "links": [], "mentions_me": False,
        "mentions": [], "reply_to": None, "attachments": [], "pinned": False,
        "compose_time": "2026-12-13T09:03:00Z", "properties": None,
    }]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / "chat-pres-1.json").write_text(json.dumps(msgs_1))
    (dir_path / "messages" / "chat-pres-2.json").write_text(json.dumps(msgs_2))
    (dir_path / "messages" / "chat-pres-3.json").write_text(json.dumps(msgs_3))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    for cid, msgs in [("chat-pres-1", msgs_1), ("chat-pres-2", msgs_2), ("chat-pres-3", msgs_3)]:
        name = "chat-" + hashlib.sha256(cid.encode()).hexdigest() + ".json"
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
        outbound = tmp / "outbound.jsonl"
        seed(syn, cache)

        sid1 = f"ses_teams{hashlib.sha256(b'chat-pres-1').hexdigest()[:24]}"
        sid2 = f"ses_teams{hashlib.sha256(b'chat-pres-2').hexdigest()[:24]}"
        sid3 = f"ses_teams{hashlib.sha256(b'chat-pres-3').hexdigest()[:24]}"

        t_init = run_case("01-presence-and-typing", [{"t": 0.6, "type": "mark", "name": "init"}], syn, cache, outbound)
        k_init = keys_of(t_init)
        txt_init = all_text(t_init)
        assert f"teams-presence-dot-{sid1}" in k_init, "Expected Available presence dot in sidebar"
        assert f"teams-presence-dot-{sid2}" in k_init, "Expected Busy presence dot in sidebar"
        assert f"teams-presence-dot-{sid3}" in k_init, "Expected Away presence dot in sidebar"
        assert "teams-header-presence" in k_init and "Available" in txt_init, "Expected Available badge in header"
        assert "teams-typing-indicator" in k_init and "Sam Sample is typing..." in txt_init, "Expected typing indicator above composer"
        print("PASS sidebar presence dots, header Available badge, and typing indicator render")

        t_switch = run_case(
            "02-switch-updates-presence-clears-typing",
            [
                {"t": 0.5, "type": "tap", "key": f"ib-{sid2}", "wait_s": 10},
                {"t": 1.1, "type": "mark", "name": "switched"},
            ],
            syn,
            cache,
            outbound,
        )
        k_switch = keys_of(t_switch)
        txt_switch = all_text(t_switch)
        assert "teams-header-presence" in k_switch and "Busy" in txt_switch, "Expected Busy badge in header after switching chat"
        assert "teams-typing-indicator" not in k_switch, "Switching to non-typing chat should clear typing indicator"
        print("PASS switching chat updates header presence to Busy and clears typing indicator")

        t_send = run_case(
            "03-send-clears-typing",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": "Sounds good"},
                {"t": 1.3, "type": "tap", "key": "submit", "wait_s": 10},
                {"t": 1.9, "type": "mark", "name": "sent"},
            ],
            syn,
            cache,
            outbound,
        )
        assert "teams-typing-indicator" not in keys_of(t_send), "Sending a message should clear typing indicator"
        print("PASS sending a message clears typing indicator cleanly")

    print("ALL PRESENCE & TYPING E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
