#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("MENTIONS_PROOF_OUT", "target/mentions-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [{
        "id": "chat-mention-1",
        "title": "Mentions Proof Chat",
        "preview": "Ready for review",
        "unread": False,
        "unread_count": 0,
        "ts": "2026-12-13T09:01:00Z",
        "folder_id": None,
        "members": [
            {"id": ACCOUNT, "name": "Synthetic User"},
            {"id": "8:orgid:sam-1", "name": "Sam Sample"},
            {"id": "8:orgid:alex-2", "name": "Alex Rivera"},
        ],
        "muted": False,
        "thread_type": "chat",
        "team_name": "",
        "last_id": "m1",
        "last_sender": "Sam Sample",
    }]
    messages = [
        {
            "id": "m1",
            "chat_id": "chat-mention-1",
            "sender_name": "Sam Sample",
            "sender_id": "8:orgid:sam-1",
            "html": "<p>Ready for review</p>",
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
    (dir_path / "messages" / "chat-mention-1.json").write_text(json.dumps(messages))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    name = "chat-" + hashlib.sha256(b"chat-mention-1").hexdigest() + ".json"
    (cache_path / name).write_text(json.dumps(envelope(messages)))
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
        env["OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS"] = "50"
        env["OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND"] = str(outbound)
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

        t_open = run_case(
            "01-mention-popover",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": "Hello @sa"},
                {"t": 1.4, "type": "mark", "name": "popover-open"},
            ],
            syn,
            cache,
            outbound,
        )
        k_open = keys_of(t_open)
        assert "teams-mention-popover" in k_open, f"Expected teams-mention-popover in keys: {sorted(k_open)}"
        assert "teams-mention-Sam-Sample" in k_open, f"Expected Sam Sample in popover: {sorted(k_open)}"
        assert "teams-mention-Alex-Rivera" not in k_open, f"Expected Alex Rivera filtered out: {sorted(k_open)}"
        print("PASS typing @sa opens filtered people popover from ext['people']")

        t_send = run_case(
            "02-mention-send",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": "Hello @sa"},
                {"t": 1.3, "type": "tap", "key": "teams-mention-Sam-Sample", "wait_s": 10},
                {"t": 1.7, "type": "type", "text": "please check"},
                {"t": 2.1, "type": "tap", "key": "submit", "wait_s": 10},
                {"t": 2.8, "type": "mark", "name": "sent"},
            ],
            syn,
            cache,
            outbound,
        )
        txt_send = all_text(t_send)
        assert "Hello @Sam Sample please check" in txt_send, f"Expected sent mention in transcript:\n{txt_send[:500]}"
        print("PASS selecting from popover inserts @Sam Sample and sends to transcript")

        lines = [json.loads(line) for line in outbound.read_text().splitlines() if line.strip()]
        lines = [record for record in lines if "type" not in record]
        assert len(lines) == 1, f"Expected 1 outbound record, got {len(lines)}: {lines}"
        rec = lines[0]
        assert rec["messageType"] == "RichText/Html", f"Expected RichText/Html: {rec}"
        assert '<at id="0">Sam Sample</at>' in rec["content"], f"Expected <at> tag in content: {rec}"
        mentions = rec.get("mentions") or []
        assert len(mentions) == 1, f"Expected 1 mention in metadata: {rec}"
        assert mentions[0]["name"] == "Sam Sample", f"Unexpected mention name: {mentions}"
        assert mentions[0]["mri"] == "8:orgid:sam-1", f"Unexpected mention mri: {mentions}"
        assert mentions[0]["mentioned"]["user"]["displayName"] == "Sam Sample", f"Unexpected Teams user metadata: {mentions}"
        (OUT / "outbound.json").write_text(json.dumps(lines, indent=2))
        print("PASS outbound JSONL records Teams <at> markup and mentions metadata")

    print("ALL MENTIONS E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
