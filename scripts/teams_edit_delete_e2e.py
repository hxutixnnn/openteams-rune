#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("EDIT_DELETE_PROOF_OUT", "target/edit-delete-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [{
        "id": "chat-ed-1",
        "title": "Edit Delete Proof Chat",
        "preview": "Got it",
        "unread": False,
        "unread_count": 0,
        "ts": "2026-12-13T09:01:00Z",
        "folder_id": None,
        "members": [
            {"id": ACCOUNT, "name": "Synthetic User"},
            {"id": "sam-1", "name": "Sam Sample"},
        ],
        "muted": False,
        "thread_type": "chat",
        "team_name": "",
        "last_id": "m2",
        "last_sender": "Sam Sample",
    }]
    messages = [
        {
            "id": "m1",
            "chat_id": "chat-ed-1",
            "sender_name": "Synthetic User",
            "sender_id": f"8:orgid:{ACCOUNT}",
            "html": "<p>Original draft</p>",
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
        },
        {
            "id": "m2",
            "chat_id": "chat-ed-1",
            "sender_name": "Sam Sample",
            "sender_id": "sam-1",
            "html": "<p>Got it</p>",
            "arrival": "2026-12-13T09:01:00Z",
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "compose_time": "2026-12-13T09:01:00Z",
            "properties": None,
        },
    ]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / "chat-ed-1.json").write_text(json.dumps(messages))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    name = "chat-" + hashlib.sha256(b"chat-ed-1").hexdigest() + ".json"
    (cache_path / name).write_text(json.dumps(envelope(messages)))
    (cache_path / "chats.json").write_text(json.dumps(envelope(chats)))
    (cache_path / "folders.json").write_text(json.dumps(envelope([])))


def run_case(name, actions, syn, cache, outbound, extra_env=None):
    seed(syn, cache)
    (cache / "outbox.json").unlink(missing_ok=True)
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
        env.update(extra_env or {})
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

        mid1 = "msg_teams" + hashlib.sha256(b"chat-ed-1\nm1").hexdigest()[:24]
        mid2 = "msg_teams" + hashlib.sha256(b"chat-ed-1\nm2").hexdigest()[:24]

        cancel_tree = run_case(
            "edit-cancel",
            [
                {"t": 0.30, "type": "tap", "key": f"teams-menu-{mid1}", "wait_s": 15},
                {"t": 0.5, "type": "tap", "key": "popup-item-edit", "wait_s": 15},
                {"t": 1.1, "type": "tap", "key": "teams-edit-cancel", "wait_s": 10},
                {"t": 1.6, "type": "mark", "name": "cancelled"},
            ],
            syn,
            cache,
            outbound,
        )
        ck = keys_of(cancel_tree)
        assert f"teams-menu-{mid1}" in ck and f"teams-menu-{mid2}" in ck
        assert "teams-edit-banner" not in ck, "edit banner did not clear on cancel"
        print("PASS only own messages show Edit/Delete and cancel clears edit banner")

        outbound_edit = tmp / "outbound-edit.jsonl"
        edit_tree = run_case(
            "edit-save",
            [
                {"t": 0.30, "type": "tap", "key": f"teams-menu-{mid1}", "wait_s": 15},
                {"t": 0.5, "type": "tap", "key": "popup-item-edit", "wait_s": 15},
                {"t": 1.0, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 1.4, "type": "type", "text": " revised"},
                {"t": 2.0, "type": "tap", "key": "submit", "wait_s": 10},
                {"t": 2.8, "type": "mark", "name": "edited"},
            ],
            syn,
            cache,
            outbound_edit,
        )
        ek = keys_of(edit_tree)
        et = all_text(edit_tree)
        assert "teams-edit-banner" not in ek, "edit banner did not clear after save"
        assert f"teams-edited-{mid1}" in ek, "missing (edited) marker"
        assert "Original draft revised" in et, f"updated text not shown in transcript"
        edit_events = [json.loads(l) for l in outbound_edit.read_text().splitlines() if l.strip()]
        edit_events = [event for event in edit_events if event.get("type") == "edit"]
        assert len(edit_events) == 1 and edit_events[0]["messageId"] == "m1", edit_events
        assert "revised" in edit_events[0]["text"], edit_events[0]
        print("PASS editing own message updates transcript with (edited) and records outbound edit JSONL")

        outbound_del = tmp / "outbound-del.jsonl"
        del_tree = run_case(
            "delete-own",
            [
                {"t": 0.30, "type": "tap", "key": f"teams-menu-{mid1}", "wait_s": 15},
                {"t": 0.5, "type": "tap", "key": "popup-item-delete", "wait_s": 15},
                {"t": 1.2, "type": "mark", "name": "deleted"},
            ],
            syn,
            cache,
            outbound_del,
        )
        dk = keys_of(del_tree)
        dt = all_text(del_tree)
        assert f"teams-deleted-{mid1}" in dk, "missing deleted state element"
        assert "This message has been deleted" in dt, "missing deleted placeholder text"
        assert f"teams-menu-{mid1}" not in dk
        del_events = [json.loads(l) for l in outbound_del.read_text().splitlines() if l.strip()]
        del_events = [event for event in del_events if event.get("type") == "delete"]
        assert len(del_events) == 1 and del_events[0] == {"type": "delete", "chat": "chat-ed-1", "messageId": "m1"}, del_events
        (OUT / "outbound.json").write_text(json.dumps({"edit": edit_events, "delete": del_events}, indent=2))
        print("PASS deleting own message shows soft-deleted state and records outbound delete JSONL")

        outbound_undo = tmp / "outbound-undo.jsonl"
        undo_tree = run_case(
            "undo-delete",
            [
                {"t": 0.30, "type": "tap", "key": f"teams-menu-{mid1}", "wait_s": 15},
                {"t": 0.5, "type": "tap", "key": "popup-item-delete", "wait_s": 15},
                {"t": 1.4, "type": "tap", "key": f"teams-undo-delete-{mid1}", "wait_s": 15},
                {"t": 2.6, "type": "mark", "name": "undone"},
            ],
            syn,
            cache,
            outbound_undo,
        )
        uk = keys_of(undo_tree)
        ut = all_text(undo_tree)
        assert f"teams-deleted-{mid1}" not in uk, "undo left the deleted placeholder"
        assert f"teams-undo-delete-{mid1}" not in uk, "undo button did not clear"
        assert "Original draft" in ut, "undo did not restore the message body"
        undo_events = [json.loads(l) for l in outbound_undo.read_text().splitlines() if l.strip()]
        assert sum(event.get("type") == "delete" for event in undo_events) == 1, undo_events
        restored = [event for event in undo_events if event.get("type") == "undelete"]
        assert restored == [{
            "type": "undelete", "chat": "chat-ed-1", "messageId": "m1", "method": "DELETE",
            "url": "https://teams.cloud.microsoft/api/chatsvc/v1/users/ME/conversations/chat-ed-1/messages/m1/properties?name=deletetime",
            "body": {"deletetime": None},
        }], restored
        rows = json.loads((cache / ("chat-" + hashlib.sha256(b"chat-ed-1").hexdigest() + ".json")).read_text())["payload"]
        properties = json.loads(rows[0]["properties"] or "{}")
        assert "deletetime" not in properties and "deleteTime" not in properties, properties
        print("PASS undo restores the body and records the evidenced DELETE deletetime transport")

        rejected_undo = run_case(
            "undo-rejected",
            [
                {"t": 0.30, "type": "tap", "key": f"teams-menu-{mid1}", "wait_s": 15},
                {"t": 0.5, "type": "tap", "key": "popup-item-delete", "wait_s": 15},
                {"t": 1.4, "type": "tap", "key": f"teams-undo-delete-{mid1}", "wait_s": 15},
                {"t": 2.8, "type": "mark", "name": "rejected-undo"},
            ],
            syn,
            cache,
            tmp / "outbound-rejected-undo.jsonl",
            {"OPENTEAMS_RUNE_SYNTHETIC_UNDO_FAIL": "Teams HTTP 400"},
        )
        ruk = keys_of(rejected_undo)
        rut = all_text(rejected_undo)
        assert f"teams-deleted-{mid1}" in ruk, "a rejected undo must restore the deleted placeholder"
        assert f"teams-undo-delete-{mid1}" in ruk, "a rejected undo must offer Undo again"
        assert "This message has been deleted" in rut
        print("PASS a rejected undo restores the deleted state")

        rejected = run_case(
            "edit-rejected",
            [
                {"t": 0.30, "type": "tap", "key": f"teams-menu-{mid1}", "wait_s": 15},
                {"t": 0.5, "type": "tap", "key": "popup-item-edit", "wait_s": 15},
                {"t": 1.0, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 1.4, "type": "type", "text": " not allowed"},
                {"t": 2.0, "type": "tap", "key": "submit", "wait_s": 10},
                {"t": 3.4, "type": "mark", "name": "rejected"},
            ],
            syn,
            cache,
            tmp / "outbound-rejected.jsonl",
            {"OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL": "Teams HTTP 400"},
        )
        rk = keys_of(rejected)
        rt = all_text(rejected)
        assert f"teams-edited-{mid1}" not in rk, "A rejected edit must not keep its (edited) marker"
        assert "Original draft" in rt and "not allowed" not in rt, "A rejected edit must show the original text"
        print("PASS a rejected edit reverts to the original message")

        rejected_del = run_case(
            "delete-rejected",
            [
                {"t": 0.30, "type": "tap", "key": f"teams-menu-{mid1}", "wait_s": 15},
                {"t": 0.5, "type": "tap", "key": "popup-item-delete", "wait_s": 15},
                {"t": 2.2, "type": "mark", "name": "rejected-delete"},
            ],
            syn,
            cache,
            tmp / "outbound-rejected-delete.jsonl",
            {"OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL": "Teams HTTP 400"},
        )
        dk2 = keys_of(rejected_del)
        dt2 = all_text(rejected_del)
        assert f"teams-deleted-{mid1}" not in dk2, "A rejected delete must not stay soft-deleted"
        assert "This message has been deleted" not in dt2, "A rejected delete must restore the message body"
        assert f"teams-menu-{mid1}" in dk2, "A rejected delete must keep the message menu"
        print("PASS a rejected delete restores the message")


if __name__ == "__main__":
    main()
