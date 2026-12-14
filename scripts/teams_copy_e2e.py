#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("COPY_PROOF_OUT", "target/copy-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [
        {
            "id": "chat-copy-1",
            "title": "Copy Action Test",
            "preview": "Outgoing note to copy",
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
            "last_id": "m2",
            "last_sender": "Synthetic User",
        },
    ]
    msgs = [
        {
            "id": "m1",
            "chat_id": "chat-copy-1",
            "sender_name": "Sam Sample",
            "sender_id": "8:orgid:sam-1",
            "html": "<p>Incoming note to copy</p>",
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
            "chat_id": "chat-copy-1",
            "sender_name": "Synthetic User",
            "sender_id": ACCOUNT,
            "html": "<p>Outgoing note to copy</p>",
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
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / "chat-copy-1.json").write_text(json.dumps(msgs))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    name = "chat-" + hashlib.sha256(b"chat-copy-1").hexdigest() + ".json"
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


def keys_with_prefix(tree, prefix):
    return [e.get("key") for e in tree.get("elements", []) if (e.get("key") or "").startswith(prefix)]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn = tmp / "syn"
        cache = tmp / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        outbound = tmp / "outbound.jsonl"
        seed(syn, cache)

        t_init = run_case("01-copy-buttons-present", [{"t": 0.6, "type": "mark", "name": "init"}], syn, cache, outbound)
        copy_btns = keys_with_prefix(t_init, "teams-menu-")
        assert len(copy_btns) == 2, f"Expected 2 copy buttons (incoming + outgoing), got: {copy_btns}"
        assert not keys_with_prefix(t_init, "teams-copied-badge-"), "Expected no Copied badge initially"
        print(f"PASS non-deleted messages render Copy buttons ({copy_btns})")

        first_btn = copy_btns[0]
        first_id = first_btn.removeprefix("teams-menu-")
        t_copied = run_case(
            "02-copy-shows-copied-pill",
            [
                {"t": 0.40, "type": "tap", "key": first_btn, "wait_s": 10},
                {"t": 0.6, "type": "tap", "key": "popup-item-copy", "wait_s": 10},
                {"t": 1.2, "type": "mark", "name": "copied"},
            ],
            syn,
            cache,
            outbound,
        )
        badges = keys_with_prefix(t_copied, "teams-copied-badge-")
        assert badges == [f"teams-copied-badge-{first_id}"], f"Expected Copied badge on {first_id}, got: {badges}"
        print(f"PASS clicking {first_btn} displays Copied feedback pill")

        second_btn = copy_btns[1]
        second_id = second_btn.removeprefix("teams-menu-")
        t_switched = run_case(
            "03-copy-moves-copied-pill-and-delete-hides",
            [
                {"t": 0.40, "type": "tap", "key": first_btn, "wait_s": 10},
                {"t": 0.6, "type": "tap", "key": "popup-item-copy", "wait_s": 10},
                {"t": 0.80, "type": "tap", "key": second_btn, "wait_s": 10},
                {"t": 1.0, "type": "tap", "key": "popup-item-copy", "wait_s": 10},
                {"t": 1.30, "type": "tap", "key": f"teams-menu-{second_id}", "wait_s": 10},
                {"t": 1.5, "type": "tap", "key": "popup-item-delete", "wait_s": 10},
                {"t": 2.0, "type": "mark", "name": "deleted"},
            ],
            syn,
            cache,
            outbound,
        )
        copy_after_del = keys_with_prefix(t_switched, "teams-menu-")
        badges_after_del = keys_with_prefix(t_switched, "teams-copied-badge-")
        assert f"teams-menu-{second_id}" not in copy_after_del, f"Deleted message should not show Copy button: {copy_after_del}"
        assert not badges_after_del, f"Deleted message should not show Copied badge: {badges_after_del}"
        print("PASS soft-deleting copied message hides Copy button and Copied pill cleanly")

    print("ALL COPY E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
