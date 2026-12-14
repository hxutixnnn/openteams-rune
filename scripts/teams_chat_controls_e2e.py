#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("CHAT_CONTROLS_PROOF_OUT", "target/chat-controls-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [
        {
            "id": "chat-ctrl-1",
            "title": "Alpha Standup",
            "preview": "Morning sync notes",
            "unread": False,
            "unread_count": 0,
            "ts": "2026-12-13T09:10:00Z",
            "folder_id": None,
            "members": [
                {"id": ACCOUNT, "name": "Synthetic User"},
                {"id": "8:orgid:sam-1", "name": "Sam Sample"},
            ],
            "muted": False,
            "pinned": False,
            "thread_type": "chat",
            "team_name": "",
            "last_id": "m1",
            "last_sender": "Sam Sample",
        },
        {
            "id": "chat-ctrl-2",
            "title": "Beta Design",
            "preview": "Updated mockups ready",
            "unread": False,
            "unread_count": 0,
            "ts": "2026-12-13T09:05:00Z",
            "folder_id": None,
            "members": [
                {"id": ACCOUNT, "name": "Synthetic User"},
                {"id": "8:orgid:alex-2", "name": "Alex Rivera"},
            ],
            "muted": False,
            "pinned": False,
            "thread_type": "chat",
            "team_name": "",
            "last_id": "m2",
            "last_sender": "Alex Rivera",
        },
    ]
    msgs_by_chat = {
        "chat-ctrl-1": [
            {
                "id": "m1",
                "chat_id": "chat-ctrl-1",
                "sender_name": "Sam Sample",
                "sender_id": "8:orgid:sam-1",
                "html": "<p>Morning sync notes</p>",
                "arrival": "2026-12-13T09:10:00Z",
                "client_message_id": None,
                "reactions": [],
                "links": [],
                "mentions_me": False,
                "mentions": [],
                "reply_to": None,
                "attachments": [],
                "pinned": False,
                "compose_time": "2026-12-13T09:10:00Z",
                "properties": None,
            }
        ],
        "chat-ctrl-2": [
            {
                "id": "m2",
                "chat_id": "chat-ctrl-2",
                "sender_name": "Alex Rivera",
                "sender_id": "8:orgid:alex-2",
                "html": "<p>Updated mockups ready</p>",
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
            }
        ],
    }
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    for cid, msgs in msgs_by_chat.items():
        (dir_path / "messages" / f"{cid}.json").write_text(json.dumps(msgs))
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

        t_pin = run_case(
            "01-pin-chat",
            [
                {"t": 0.5, "type": "tap", "key": "teams-toggle-pin-chat", "wait_s": 10},
                {"t": 1.0, "type": "mark", "name": "pinned"},
            ],
            syn,
            cache,
            outbound,
        )
        k_pin = keys_of(t_pin)
        txt_pin = all_text(t_pin)
        assert any("teams-pinned" in k for k in k_pin), f"Expected Pinned section header in sidebar: {sorted(k for k in k_pin if 'pin' in k)}"
        assert "Pinned" in txt_pin and "Unpin chat" in txt_pin, "Expected Pinned header and Unpin chat button"

        t_unpin = run_case(
            "02-unpin-chat",
            [
                {"t": 0.5, "type": "tap", "key": "teams-toggle-pin-chat", "wait_s": 10},
                {"t": 1.0, "type": "tap", "key": "teams-toggle-pin-chat", "wait_s": 10},
                {"t": 1.5, "type": "mark", "name": "unpinned"},
            ],
            syn,
            cache,
            outbound,
        )
        k_unpin = keys_of(t_unpin)
        assert not any("teams-pinned" in k for k in k_unpin), "Unpinning chat should remove Pinned section header"
        assert "Pin chat" in all_text(t_unpin), "Expected Pin chat button after unpinning"
        print("PASS pinning a chat moves it into top Pinned section and unpinning restores it")

        t_mute = run_case(
            "03-mute-chat",
            [
                {"t": 0.5, "type": "tap", "key": "teams-toggle-mute-chat", "wait_s": 10},
                {"t": 1.0, "type": "mark", "name": "muted"},
            ],
            syn,
            cache,
            outbound,
        )
        k_mute = keys_of(t_mute)
        txt_mute = all_text(t_mute)
        assert "teams-header-muted" in k_mute, f"Expected teams-header-muted badge: {sorted(k for k in k_mute if 'mute' in k)}"
        assert any(k.startswith("teams-muted-badge-") for k in k_mute), "Expected sidebar Muted badge"
        assert "Muted" in txt_mute and "Unmute" in txt_mute, "Expected Muted label and Unmute button"

        t_unmute = run_case(
            "04-unmute-chat",
            [
                {"t": 0.5, "type": "tap", "key": "teams-toggle-mute-chat", "wait_s": 10},
                {"t": 1.0, "type": "tap", "key": "teams-toggle-mute-chat", "wait_s": 10},
                {"t": 1.5, "type": "mark", "name": "unmuted"},
            ],
            syn,
            cache,
            outbound,
        )
        k_unmute = keys_of(t_unmute)
        assert "teams-header-muted" not in k_unmute, "Unmuting should clear header Muted badge"
        assert not any(k.startswith("teams-muted-badge-") for k in k_unmute), "Unmuting should clear sidebar Muted badge"
        print("PASS muting shows Muted badge in sidebar & header and unmuting clears both")

        lines = [json.loads(line) for line in outbound.read_text().splitlines() if line.strip()]
        types = [r.get("type") for r in lines]
        for expected in ("pin_chat", "unpin_chat", "mute_chat", "unmute_chat"):
            assert expected in types, f"Expected {expected} in outbound JSONL: {lines}"
        (OUT / "outbound.json").write_text(json.dumps(lines, indent=2))
        print("PASS outbound JSONL records pin_chat, unpin_chat, mute_chat, and unmute_chat events")

    print("ALL CHAT CONTROLS E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
