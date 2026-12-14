#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("REACTIONS_PROOF_OUT", "target/reactions-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [{
        "id": "chat-react-1",
        "title": "Reactions Proof Chat",
        "preview": "Ship it!",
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
        "chat_id": "chat-react-1",
        "sender_name": "Sam Sample",
        "sender_id": "sam-1",
        "html": "<p>Ship it!</p>",
        "arrival": "2026-12-13T09:00:00Z",
        "client_message_id": None,
        "reactions": [{"key": "like", "count": 2}],
        "links": [],
        "mentions_me": False,
        "mentions": [],
        "reply_to": None,
        "attachments": [],
        "pinned": False,
        "compose_time": "",
        "properties": json.dumps({"emotions": [{"key": "like", "users": [{"mri": "sam-1"}]}]}),
    }]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / "chat-react-1.json").write_text(json.dumps(messages))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    name = "chat-" + hashlib.sha256(b"chat-react-1").hexdigest() + ".json"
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


def label_of(tree, key):
    for e in tree.get("elements", []):
        if e.get("key") == key:
            return e.get("label") or ""
    return None


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn = tmp / "syn"
        cache = tmp / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        outbound = tmp / "outbound.jsonl"
        seed(syn, cache)

        mid_digest = hashlib.sha256(b"chat-react-1\nm1").hexdigest()[:24]
        mid = f"msg_teams{mid_digest}"

        source = syn / "messages" / "chat-react-1.json"
        original = source.read_text()
        messages = json.loads(original)
        messages[0]["properties"] = json.dumps({"emotions": [{"key": "like", "users": [{"mri": "sam-1"}, {"mri": "synthetic-account"}]}]})
        source.write_text(json.dumps(messages))
        pill = f"teams-pill-{mid}-like"
        hover = run_case("react-hover", [
            {"t": 0.3, "type": "move", "key": pill},
            {"t": 1.8, "type": "mark", "name": "hover"},
        ], syn, cache, outbound)
        help_text = next(e.get("help") for e in hover["elements"] if e.get("key") == pill)
        assert help_text == "like: You, Sam Sample", help_text
        removed = run_case("remove-own", [
            {"t": 0.4, "type": "tap", "key": pill},
            {"t": 1.0, "type": "mark", "name": "removed"},
        ], syn, cache, outbound)
        assert label_of(removed, pill) == "Toggle like reaction (1)"
        removed_events = [
            json.loads(line)
            for line in outbound.read_text().splitlines()
            if line.strip() and json.loads(line).get("type") == "reaction"
        ]
        assert len(removed_events) == 1 and removed_events[0]["action"] == "remove", removed_events
        source.write_text(original)
        print("PASS reactor names and removing a pre-existing own reaction")
        added_tree = run_case(
            "react-add",
            [
                {"t": 0.1, "type": "move", "key": "teams-incoming"},
                {"t": 0.3, "type": "move", "key": f"teams-react-{mid}-heart"},
                {"t": 0.5, "type": "tap", "key": f"teams-react-{mid}-heart", "wait_s": 15},
                {"t": 1.1, "type": "tap", "key": f"teams-pill-{mid}-like", "wait_s": 10},
                {"t": 1.7, "type": "mark", "name": "added"},
            ],
            syn,
            cache,
            outbound,
        )
        assert label_of(added_tree, f"teams-pill-{mid}-heart") == "Toggle heart reaction (1)", label_of(added_tree, f"teams-pill-{mid}-heart")
        assert label_of(added_tree, f"teams-pill-{mid}-like") == "Toggle like reaction (3)", label_of(added_tree, f"teams-pill-{mid}-like")
        print("PASS adding heart reaction creates pill (1) and toggling like increments pill (2 -> 3)")

        outbound2 = tmp / "outbound2.jsonl"
        toggled_tree = run_case(
            "react-toggle-off",
            [
                {"t": 0.1, "type": "move", "key": "teams-incoming"},
                {"t": 0.3, "type": "move", "key": f"teams-react-{mid}-heart"},
                {"t": 0.5, "type": "tap", "key": f"teams-react-{mid}-heart", "wait_s": 15},
                {"t": 1.0, "type": "tap", "key": f"teams-pill-{mid}-heart", "wait_s": 10},
                {"t": 1.6, "type": "mark", "name": "toggled-off"},
            ],
            syn,
            cache,
            outbound2,
        )
        assert label_of(toggled_tree, f"teams-pill-{mid}-heart") is None, "heart pill should disappear when toggled off"
        print("PASS toggling heart reaction off removes pill")

        events = [json.loads(line) for line in outbound2.read_text().splitlines() if line.strip()]
        events = [event for event in events if event.get("type") == "reaction"]
        (OUT / "outbound.json").write_text(json.dumps(events, indent=2))
        assert len(events) == 2, f"expected 2 reaction events, got {events}"
        assert events[0] == {"type": "reaction", "action": "add", "chat": "chat-react-1", "messageId": "m1", "key": "heart"}, events[0]
        assert events[1] == {"type": "reaction", "action": "remove", "chat": "chat-react-1", "messageId": "m1", "key": "heart"}, events[1]
        print("PASS outbound JSONL records add and remove reaction events")


if __name__ == "__main__":
    main()
