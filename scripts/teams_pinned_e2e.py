#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("PINNED_PROOF_OUT", "target/pinned-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [
        {
            "id": "chat-pin-1",
            "title": "Release Ops",
            "preview": "Deploy checklist for Friday",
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
            "chat_id": "chat-pin-1",
            "sender_name": "Sam Sample",
            "sender_id": "8:orgid:sam-1",
            "html": "<p>Deploy checklist for Friday</p>",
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
        },
    ]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / "chat-pin-1.json").write_text(json.dumps(msgs))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    name = "chat-" + hashlib.sha256(b"chat-pin-1").hexdigest() + ".json"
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
        pin_keys = sorted(k for k in keys_of(t_init) if k.startswith("teams-menu-"))
        assert pin_keys, f"Expected a teams-menu-* button: {sorted(k for k in keys_of(t_init) if 'teams' in k)}"
        pin_key = pin_keys[0]
        row_id = pin_key.removeprefix("teams-menu-")

        t_pin = run_case(
            "01-pin-and-banner-highlight",
            [
                {"t": 0.30, "type": "tap", "key": pin_key, "wait_s": 10},
                {"t": 0.5, "type": "tap", "key": "popup-item-pin", "wait_s": 10},
                {"t": 1.0, "type": "tap", "key": "teams-pinned-banner", "wait_s": 10},
                {"t": 1.5, "type": "mark", "name": "pinned"},
            ],
            syn,
            cache,
            outbound,
        )
        k_pin = keys_of(t_pin)
        txt_pin = all_text(t_pin)
        assert "teams-pinned-banner" in k_pin, f"Expected teams-pinned-banner: {sorted(k for k in k_pin if 'pin' in k)}"
        assert f"teams-pinned-badge-{row_id}" in k_pin, "Expected Pinned badge on message"
        assert "Pinned (1)" in txt_pin and "Deploy checklist for Friday" in txt_pin, "Expected pinned preview in banner"
        assert f"teams-search-highlight-{row_id}" in k_pin, "Clicking pinned banner should highlight pinned message"
        print("PASS pinning shows header banner + badge and clicking banner highlights message")

        t_unpin = run_case(
            "02-unpin-removes-banner",
            [
                {"t": 0.30, "type": "tap", "key": f"teams-menu-{row_id}", "wait_s": 10},
                {"t": 0.5, "type": "tap", "key": "popup-item-pin", "wait_s": 10},
                {"t": 0.80, "type": "tap", "key": f"teams-menu-{row_id}", "wait_s": 10},
                {"t": 1.0, "type": "tap", "key": "popup-item-pin", "wait_s": 10},
                {"t": 1.5, "type": "mark", "name": "unpinned"},
            ],
            syn,
            cache,
            outbound,
        )
        k_unpin = keys_of(t_unpin)
        assert "teams-pinned-banner" not in k_unpin, "Unpinning should remove header pinned banner"
        assert f"teams-pinned-badge-{row_id}" not in k_unpin, "Unpinning should remove Pinned badge"
        print("PASS unpinning removes header banner and Pinned badge cleanly")

        lines = [json.loads(line) for line in outbound.read_text().splitlines() if line.strip()]
        types = [r.get("type") for r in lines]
        assert "pin" in types and "unpin" in types, f"Expected pin and unpin events in outbound JSONL: {lines}"
        (OUT / "outbound.json").write_text(json.dumps(lines, indent=2))
        print("PASS outbound JSONL records pin and unpin events")

    print("ALL PINNED E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
