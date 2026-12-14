#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("REPLY_PROOF_OUT", "target/reply-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [{
        "id": "chat-reply-1",
        "title": "Reply Proof Chat",
        "preview": "Can you check the release notes?",
        "unread": False,
        "unread_count": 0,
        "ts": "2026-12-13T09:00:00Z",
        "folder_id": None,
        "members": [
            {"id": "synthetic-account", "name": "Synthetic User"},
            {"id": "sam-1", "name": "Sam Sample"},
        ],
        "muted": False,
        "thread_type": "chat",
        "team_name": "",
        "last_id": "m1",
        "last_sender": "Sam Sample",
    }]
    messages = [{
        "id": "m1",
        "chat_id": "chat-reply-1",
        "sender_name": "Sam Sample",
        "sender_id": "sam-1",
        "html": "<p>Can you check the release notes?</p>",
        "arrival": "2026-12-13T09:00:00Z",
        "client_message_id": None,
        "reactions": [],
        "links": [],
        "mentions_me": False,
        "mentions": [],
        "reply_to": None,
        "attachments": [],
        "pinned": False,
        "compose_time": "",
        "properties": None,
    }]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / "chat-reply-1.json").write_text(json.dumps(messages))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    name = "chat-" + hashlib.sha256(b"chat-reply-1").hexdigest() + ".json"
    (cache_path / name).write_text(json.dumps(envelope(messages)))
    (cache_path / "chats.json").write_text(json.dumps(envelope(chats)))
    (cache_path / "folders.json").write_text(json.dumps(envelope([])))


def run_case(name, actions, syn, cache, outbound=None):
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
        if outbound is not None:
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


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn = tmp / "syn"
        cache = tmp / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        outbound = tmp / "outbound.jsonl"
        seed(syn, cache)

        mid_digest = hashlib.sha256(b"chat-reply-1\nm1").hexdigest()[:24]
        reply_key = f"teams-menu-msg_teams{mid_digest}"

        banner_tree = run_case(
            "reply-banner",
            [
                {"t": 0.30, "type": "tap", "key": reply_key, "wait_s": 15},
                {"t": 0.5, "type": "tap", "key": "popup-item-reply", "wait_s": 15},
                {"t": 1.2, "type": "mark", "name": "banner-open"},
            ],
            syn,
            cache,
        )
        banner_keys = {e.get("key") for e in banner_tree.get("elements", [])}
        banner_texts = " ".join((e.get("text") or "") for e in banner_tree.get("elements", []))
        assert "teams-reply-banner" in banner_keys, f"missing teams-reply-banner in {sorted(k for k in banner_keys if k and 'teams' in k)}"
        assert "teams-reply-cancel" in banner_keys, "missing teams-reply-cancel"
        assert "Replying to Sam Sample: Can you check the release notes?" in banner_texts, f"banner text mismatch"
        print("PASS reply banner opens with sender and preview")

        cancelled_tree = run_case(
            "reply-cancel",
            [
                {"t": 0.30, "type": "tap", "key": reply_key, "wait_s": 15},
                {"t": 0.5, "type": "tap", "key": "popup-item-reply", "wait_s": 15},
                {"t": 1.1, "type": "tap", "key": "teams-reply-cancel", "wait_s": 10},
                {"t": 1.6, "type": "mark", "name": "banner-cancelled"},
            ],
            syn,
            cache,
        )
        cancelled_keys = {e.get("key") for e in cancelled_tree.get("elements", [])}
        assert "teams-reply-banner" not in cancelled_keys, "banner did not clear on cancel"
        print("PASS reply banner clears on cancel")

        sent_tree = run_case(
            "reply-sent",
            [
                {"t": 0.30, "type": "tap", "key": reply_key, "wait_s": 15},
                {"t": 0.5, "type": "tap", "key": "popup-item-reply", "wait_s": 15},
                {"t": 1.0, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 1.4, "type": "type", "text": "Looks good to ship"},
                {"t": 2.0, "type": "tap", "key": "submit", "wait_s": 10},
                {"t": 2.6, "type": "tap", "key": "submit"},
                {"t": 3.5, "type": "mark", "name": "sent"},
            ],
            syn,
            cache,
            outbound=outbound,
        )
        sent_keys = {e.get("key") for e in sent_tree.get("elements", [])}
        assert "teams-reply-banner" not in sent_keys, "banner did not clear after send"
        print("PASS reply banner clears after send")

        assert outbound.exists(), "outbound.jsonl missing"
        lines = [json.loads(line) for line in outbound.read_text().splitlines() if line.strip()]
        lines = [record for record in lines if "type" not in record]
        assert len(lines) >= 1, f"expected outbound message, got {len(lines)}"
        msg = lines[-1]
        (OUT / "outbound.json").write_text(json.dumps(msg, indent=2))
        assert msg["messageType"] == "RichText/Html", f"unexpected messageType: {msg['messageType']}"
        assert 'itemtype="http://schema.skype.com/Reply"' in msg["content"], "missing Reply blockquote in content"
        assert 'itemid="m1"' in msg["content"], "missing m1 itemid in content"
        assert "Looks good to ship" in msg["content"], "missing reply body in content"
        assert msg["replyTo"]["messageId"] == "m1", f"unexpected replyTo: {msg['replyTo']}"
        assert msg["replyTo"]["senderName"] == "Sam Sample"
        assert "Can you check the release notes?" in msg["replyTo"]["preview"]
        print("PASS outbound JSONL contains RichText/Html Reply blockquote and replyTo metadata")


if __name__ == "__main__":
    main()
