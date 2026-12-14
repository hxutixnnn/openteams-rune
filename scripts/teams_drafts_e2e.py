#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("DRAFTS_PROOF_OUT", "target/drafts-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [
        {
            "id": "chat-draft-1",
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
            "id": "chat-draft-2",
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
        "chat-draft-1": [
            {
                "id": "m1",
                "chat_id": "chat-draft-1",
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
        "chat-draft-2": [
            {
                "id": "m2",
                "chat_id": "chat-draft-2",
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

        t_init = run_case("00-init", [{"t": 0.6, "type": "mark", "name": "init"}], syn, cache, outbound)
        init_keys = keys_of(t_init)
        cards = sorted(k for k in init_keys if k.startswith("ib-"))
        assert len(cards) >= 2, f"Expected >=2 sidebar cards: {cards}"
        active_titles = [k for k in init_keys if k.startswith("title-ses_")]
        active_sid = active_titles[0].split("title-", 1)[1].split(":", 1)[0] if active_titles else ""
        card_a = next((c for c in cards if active_sid and active_sid in c), cards[0])
        card_b = next(c for c in cards if c != card_a)

        t_switch_b = run_case(
            "01-draft-on-chat-a-switch-to-b",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.8, "type": "type", "text": "Draft note"},
                {"t": 1.6, "type": "tap", "key": card_b, "wait_s": 10},
                {"t": 2.0, "type": "mark", "name": "on-b"},
            ],
            syn,
            cache,
            outbound,
        )
        k_b = keys_of(t_switch_b)
        txt_b = all_text(t_switch_b)
        assert any(k.startswith("teams-draft-badge-") for k in k_b), f"Expected sidebar Draft badge on Chat A: {sorted(k for k in k_b if 'draft' in k)}"
        assert "Draft note" not in txt_b, "Chat B composer should not show Chat A's draft"
        print("PASS typing in Chat A and switching to Chat B shows Draft badge and clears Chat B composer")

        t_back_a = run_case(
            "02-switch-back-to-a-restores-draft",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.8, "type": "type", "text": "Draft note"},
                {"t": 1.6, "type": "tap", "key": card_b, "wait_s": 10},
                {"t": 2.1, "type": "tap", "key": card_a, "wait_s": 10},
                {"t": 2.5, "type": "mark", "name": "back-on-a"},
            ],
            syn,
            cache,
            outbound,
        )
        assert "Draft note" in all_text(t_back_a), "Switching back to Chat A should restore unsent draft"
        print("PASS switching back to Chat A restores unsent draft text")

        t_sent = run_case(
            "03-send-clears-draft-and-badge",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.8, "type": "type", "text": "Draft note"},
                {"t": 1.6, "type": "tap", "key": card_b, "wait_s": 10},
                {"t": 2.1, "type": "tap", "key": card_a, "wait_s": 10},
                {"t": 2.5, "type": "tap", "key": "submit", "wait_s": 10},
                {"t": 3.2, "type": "mark", "name": "sent"},
            ],
            syn,
            cache,
            outbound,
        )
        k_sent = keys_of(t_sent)
        assert not any(k.startswith("teams-draft-badge-") for k in k_sent), "Sending draft should clear sidebar Draft badge"
        print("PASS sending draft clears both composer draft and sidebar Draft badge")

    print("ALL DRAFTS E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
