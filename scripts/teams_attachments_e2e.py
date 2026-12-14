#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("ATTACHMENTS_PROOF_OUT", "target/attachments-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [
        {
            "id": "chat-attach-1",
            "title": "Design Review",
            "preview": "Sharing the Q4 roadmap and spec",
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
    ]
    msgs = [
        {
            "id": "m1",
            "chat_id": "chat-attach-1",
            "sender_name": "Sam Sample",
            "sender_id": "8:orgid:sam-1",
            "html": "<p>Sharing the Q4 roadmap and spec</p>",
            "arrival": "2026-12-13T09:05:00Z",
            "client_message_id": None,
            "reactions": [],
            "links": [
                {"text": "Design Spec", "url": "https://docs.contoso.com/specs/q4"},
            ],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [
                {
                    "name": "Q4-Roadmap.pdf",
                    "url": "https://contoso.sharepoint.com/sites/eng/Q4-Roadmap.pdf",
                    "kind": "pdf",
                    "size": "2.4 MB",
                },
            ],
            "pinned": False,
            "compose_time": "2026-12-13T09:05:00Z",
            "properties": None,
        },
    ]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / "chat-attach-1.json").write_text(json.dumps(msgs))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    name = "chat-" + hashlib.sha256(b"chat-attach-1").hexdigest() + ".json"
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

        t_cards = run_case(
            "01-attachment-and-link-cards",
            [
                {"t": 0.6, "type": "mark", "name": "rendered"},
            ],
            syn,
            cache,
        )
        k_cards = keys_of(t_cards)
        txt_cards = all_text(t_cards)
        assert any(k.startswith("teams-attachment-") for k in k_cards), f"Expected attachment card key: {sorted(k for k in k_cards if 'teams' in k)}"
        assert "Q4-Roadmap.pdf" in txt_cards and "PDF" in txt_cards, "Expected Q4-Roadmap.pdf and PDF badge"
        assert "contoso.sharepoint.com" in txt_cards and "2.4 MB" in txt_cards, "Expected host and size metadata"
        print("PASS file attachment card renders with filename, PDF badge, host, and size")

        assert any(k.startswith("teams-link-card-") for k in k_cards), f"Expected link card key: {sorted(k for k in k_cards if 'teams' in k)}"
        assert "Design Spec" in txt_cards and "docs.contoso.com" in txt_cards, "Expected Design Spec and docs.contoso.com"
        print("PASS rich link preview card renders with title and host")

        t_shared = run_case(
            "02-inspector-shared-highlights-message",
            [
                {"t": 0.5, "type": "tap", "key": "teams-inspector-tab-shared", "wait_s": 10},
                {"t": 1.0, "type": "tap", "key": "teams-shared-0", "wait_s": 10},
                {"t": 1.5, "type": "mark", "name": "highlighted"},
            ],
            syn,
            cache,
        )
        k_shared = keys_of(t_shared)
        txt_shared = all_text(t_shared)
        assert "Shared in this chat (2)" in txt_shared, f"Expected Shared in this chat (2)"
        assert any(k.startswith("teams-search-highlight-") for k in k_shared), f"Expected message highlight after clicking shared item: {sorted(k for k in k_shared if 'highlight' in k or 'shared' in k)}"
        print("PASS Inspector Shared tab lists shared items and clicking one highlights its message")

    print("ALL ATTACHMENTS E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
