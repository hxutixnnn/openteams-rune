#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from teams_pin_fixtures import BASE, CHAT, ITEM, OTHER, acknowledged, calls, push, result, store, thread

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("PINNED_PROOF_OUT", "target/pinned-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    thread(dir_path, "thread-pins", [])
    thread(dir_path, "before-pin", [])
    thread(dir_path, "before-unpin", [ITEM])
    result(dir_path, "pin")
    result(dir_path, "unpin")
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


def extra(case):
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache = root / "syn", root / "cache"
        cache.mkdir()
        seed(syn, cache)
        wire = OUT / (case + ".jsonl")
        wire.write_text("")
        row = "msg_teams" + hashlib.sha256(f"{CHAT}\nm1".encode()).hexdigest()[:24]
        actions = []
        path = syn / "messages" / f"{CHAT}.json"
        msgs = json.loads(path.read_text())
        update = {"userId": "8:orgid:alex-2", "eventtime": 1800456799000, "operation": "pinned"}
        chats = json.loads((syn / "chats.json").read_text())
        chats[0]["members"].append({"id": update["userId"], "name": "Alex Rivera"})
        store(syn / "chats.json", chats)
        if case in ("live-pin", "live-unpin"):
            add = case == "live-pin"
            thread(syn, "thread-pins", [] if add else [ITEM])
            update["operation"] = "pinned" if add else "unpinned"
            msgs[0]["pinned"] = not add
            store(path, msgs)

            def publish():
                msgs[0].update(pinned=add, properties=json.dumps({"pinned": json.dumps({"pinnedTime":
                               update["eventtime"] if add else -1})}))
                msgs.append(dict(msgs[0], id="evt", html=json.dumps(update), pinned=False, properties=None,
                                 message_type="ThreadActivity/PinnedItemsUpdate", arrival="2026-12-13T09:06:00Z"))
                store(path, msgs)
                thread(syn, "thread-pins", [ITEM] if add else [])

            event = {"resourceType": "ThreadPropertyUpdate", "resource": {"id": CHAT}}
            worker = push(syn, wire, "messaging", event, publish)
        elif case == "older-pin":
            thread(syn, "thread-pins", [{"itemType": "Message", "itemId": "m0"}])
            store(syn / "search-target.json", {"message": {"id": "m0", "messageType": "RichText/Html",
                  "from": "8:orgid:alex-2", "imDisplayName": "Alex Rivera", "content": "<p>Original deployment plan</p>",
                  "originalArrivalTime": "2026-11-03T05:00:00Z", "properties": {}}})
            actions.append({"t": 1.1, "type": "tap", "key": "teams-pinned-banner", "wait_s": 10})
        else:
            thread(syn, "before-pin", [OTHER])
            if case == "rejected":
                result(syn, "pin", status=403)
            if case == "corrupt":
                result(syn, "before-pin", {"id": CHAT, "properties": {"pinnedItems": "{"}})
            actions.extend([{"t": 1.0, "type": "tap", "key": "teams-menu-" + row, "wait_s": 10},
                            {"t": 1.36, "type": "tap", "key": "popup-item-pin", "wait_s": 10}])
        actions.append({"t": 2.75 if case.startswith("live") else 2.1, "type": "mark", "name": case})
        tree = run_case(case, actions, syn, cache, wire)
        keys, text = keys_of(tree), all_text(tree)
        assert calls(wire, "thread-pins")[0]["url"] == BASE + f"threads/{CHAT}?view=msnp24Equivalent"
        assert ("teams-pinned-banner" in keys) == (case in ("live-pin", "older-pin", "preserve"))
        if case.startswith("live"):
            worker.join()
            acknowledged(wire)
            assert len(calls(wire, "thread-pins")) >= 2
            assert ("teams-pinned-badge-" + row in keys) == add
            assert "Alex Rivera " + update["operation"] + " a message." in text, text
            if add:
                assert "Pinned by Alex Rivera" in text and "Sam Sample: Deploy checklist" in text, text
            assert not calls(wire, "pin") and not calls(wire, "unpin")
        elif case == "older-pin":
            old = "msg_teams" + hashlib.sha256(f"{CHAT}\nm0".encode()).hexdigest()[:24]
            assert "teams-search-highlight-" + old in keys and "Original deployment plan" in text
            assert "Deploy checklist for Friday" in text and calls(wire, "search_target")[0]["url"].endswith("/messages/m0")
        elif case == "corrupt":
            assert "Could not read pinned messages." in text and not calls(wire, "pin")
        elif case == "rejected":
            assert "Teams did not confirm the pinned message change." in text and len(calls(wire, "pin")) == 1
        else:
            assert "Pinned (2)" in text and "Pinned by You" in text
            assert json.loads(calls(wire, "pin")[0]["body"]["pinnedItems"]) == [ITEM, OTHER]
        print(f"PASS {case}: pinned messages", flush=True)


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
        assert "Pinned by You" in txt_pin and "Pinned by Sam Sample" not in txt_pin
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
        for event in [e for e in lines if e["type"] in ("pin", "unpin")]:
            assert event["method"] == "PUT" and event["url"] == BASE + f"threads/{CHAT}/properties?name=pinnedItems"
            assert event["headers"]["X-MS-Migration"] == "True" and event["headers"]["content-type"] == "application/json"
            assert list(event["body"]) == ["pinnedItems"]
            assert json.loads(event["body"]["pinnedItems"]) == ([ITEM] if event["type"] == "pin" else [])
        (OUT / "outbound.json").write_text(json.dumps(lines, indent=2))
        print("PASS outbound JSONL records pin and unpin events")

    for case in ("live-pin", "live-unpin", "older-pin", "preserve", "rejected", "corrupt"):
        extra(case)
    print("ALL PINNED E2E CHECKS PASSED (9/9)")


if __name__ == "__main__":
    main()
