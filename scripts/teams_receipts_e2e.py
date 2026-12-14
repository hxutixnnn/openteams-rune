#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("RECEIPTS_PROOF_OUT", "target/receipts-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [
        {
            "id": "chat-rcpt-1",
            "title": "Receipt Check",
            "preview": "Shipped the build",
            "unread": False,
            "unread_count": 0,
            "ts": "2026-12-13T09:08:00Z",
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
            "read_horizon": "2026-12-13T09:10:00Z",
        },
    ]
    msgs = [
        {
            "id": "m1",
            "chat_id": "chat-rcpt-1",
            "sender_name": "Sam Sample",
            "sender_id": "8:orgid:sam-1",
            "html": "<p>Ready for review?</p>",
            "arrival": "2026-12-13T09:05:00Z",
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "delivery": "",
            "compose_time": "2026-12-13T09:05:00Z",
            "properties": None,
        },
        {
            "id": "m2",
            "chat_id": "chat-rcpt-1",
            "sender_name": "Synthetic User",
            "sender_id": ACCOUNT,
            "html": "<p>Shipped the build</p>",
            "arrival": "2026-12-13T09:08:00Z",
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "delivery": "",
            "compose_time": "2026-12-13T09:08:00Z",
            "properties": None,
        },
    ]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / "chat-rcpt-1.json").write_text(json.dumps(msgs))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    name = "chat-" + hashlib.sha256(b"chat-rcpt-1").hexdigest() + ".json"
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


def receipts_of(tree):
    return {e.get("key"): (e.get("text") or "") for e in tree.get("elements", []) if (e.get("key") or "").startswith("teams-receipt-")}


def keys_of(tree):
    return {e.get("key") for e in tree.get("elements", []) if e.get("key")}


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn = tmp / "syn"
        cache = tmp / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        outbound = tmp / "outbound.jsonl"
        seed(syn, cache)

        t_init = run_case("01-seen-and-incoming", [{"t": 0.6, "type": "mark", "name": "init"}], syn, cache, outbound)
        r_init = receipts_of(t_init)
        assert len(r_init) == 1, f"Expected exactly 1 receipt (own message only, none on incoming): {r_init}"
        own_rcpt_key, own_rcpt_val = next(iter(r_init.items()))
        assert own_rcpt_val == "Seen", f"Expected Seen receipt for own message before read_horizon: {r_init}"
        print("PASS existing own message before read horizon shows Seen and incoming shows no receipt")

        t_sent = run_case(
            "02-new-outgoing-sent",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.8, "type": "type", "text": "Follow up"},
                {"t": 1.6, "type": "tap", "key": "submit", "wait_s": 10},
                {"t": 2.3, "type": "mark", "name": "sent"},
            ],
            syn,
            cache,
            outbound,
        )
        r_sent = receipts_of(t_sent)
        assert "Sent" in r_sent.values(), f"Expected Sent receipt on newly sent own message: {r_sent}"
        print("PASS newly sent own message shows Sent receipt")

        delete_menu = own_rcpt_key.replace("teams-receipt-", "teams-menu-")
        t_del = run_case(
            "03-delete-clears-receipt",
            [
                {"t": 0.30, "type": "tap", "key": delete_menu, "wait_s": 10},
                {"t": 0.5, "type": "tap", "key": "popup-item-delete", "wait_s": 10},
                {"t": 1.1, "type": "mark", "name": "deleted"},
            ],
            syn,
            cache,
            outbound,
        )
        r_del = receipts_of(t_del)
        assert own_rcpt_key not in r_del, f"Soft-deleting own message should clear its receipt: {r_del}"
        print("PASS soft-deleting own message clears its receipt cleanly")

    print("ALL RECEIPTS E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
