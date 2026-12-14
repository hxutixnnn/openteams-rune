#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("SIDEBAR_FILTER_PROOF_OUT", "target/sidebar-filter-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [
        {
            "id": "chat-filter-1",
            "title": "Design Critique",
            "preview": "Updated hero spacing",
            "unread": False,
            "unread_count": 0,
            "ts": "2026-12-13T12:01:00Z",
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
            "id": "chat-filter-2",
            "title": "Release Ops",
            "preview": "Canary rollout green",
            "unread": False,
            "unread_count": 0,
            "ts": "2026-12-13T12:00:00Z",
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
    msgs1 = [
        {
            "id": "m1",
            "chat_id": "chat-filter-1",
            "sender_name": "Sam Sample",
            "sender_id": "8:orgid:sam-1",
            "html": "<p>Updated hero spacing</p>",
            "arrival": "2026-12-13T12:01:00Z",
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "delivery": "",
            "compose_time": "2026-12-13T12:01:00Z",
            "properties": None,
        },
    ]
    msgs2 = [
        {
            "id": "m2",
            "chat_id": "chat-filter-2",
            "sender_name": "Alex Rivera",
            "sender_id": "8:orgid:alex-2",
            "html": "<p>Canary rollout green</p>",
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
    ]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / "chat-filter-1.json").write_text(json.dumps(msgs1))
    (dir_path / "messages" / "chat-filter-2.json").write_text(json.dumps(msgs2))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    for cid, msgs in [("chat-filter-1", msgs1), ("chat-filter-2", msgs2)]:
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


def has_key(tree, key):
    return any(e.get("key") == key for e in tree.get("elements", []))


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

        t_filtered = run_case(
            "01-filter-by-title",
            [
                {"t": 0.6, "type": "click", "key": "teams-sidebar-filter-input", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": "Release"},
                {"t": 1.4, "type": "mark", "name": "filtered"},
            ],
            syn,
            cache,
            outbound,
        )
        txt = all_text(t_filtered)
        assert "Release Ops" in txt, f"Expected Release Ops to match filter: {txt[:300]}"
        assert has_key(t_filtered, "teams-sidebar-filter-clear"), "Expected Clear button when filter has text"
        assert not has_key(t_filtered, "teams-sidebar-filter-empty"), "Should not show empty state when chat matches"
        print("PASS typing in sidebar filter narrows chats and shows Clear button")

        t_empty = run_case(
            "02-filter-empty-state",
            [
                {"t": 0.6, "type": "click", "key": "teams-sidebar-filter-input", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": "zzzz-no-match"},
                {"t": 1.4, "type": "mark", "name": "empty"},
            ],
            syn,
            cache,
            outbound,
        )
        assert has_key(t_empty, "teams-sidebar-filter-empty"), "Expected No matching chats empty state"
        print("PASS non-matching filter query displays No matching chats empty state")

        t_cleared = run_case(
            "03-filter-clear-restores",
            [
                {"t": 0.6, "type": "click", "key": "teams-sidebar-filter-input", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": "zzzz-no-match"},
                {"t": 1.3, "type": "tap", "key": "teams-sidebar-filter-clear", "wait_s": 10},
                {"t": 1.8, "type": "mark", "name": "cleared"},
            ],
            syn,
            cache,
            outbound,
        )
        txt_cleared = all_text(t_cleared)
        assert not has_key(t_cleared, "teams-sidebar-filter-empty"), "Empty state should clear after Clear button"
        assert not has_key(t_cleared, "teams-sidebar-filter-clear"), "Clear button should hide when filter is empty"
        assert "Design Critique" in txt_cleared and "Release Ops" in txt_cleared, "Both chats should restore after Clear"
        print("PASS clicking Clear restores all chats and hides empty state")

    print("ALL SIDEBAR FILTER E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
