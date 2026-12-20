#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("SEARCH_PROOF_OUT", "target/search-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"
SAM = "00000000-0000-0000-0000-0000000000c1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    images = cache_path / "images"
    images.mkdir(exist_ok=True)
    photo = pathlib.Path(__file__).resolve().parents[1] / "apps/desktop/assets/teams-inline.png"
    (images / hashlib.sha256(f"photo:{SAM}".encode()).hexdigest()).write_bytes(photo.read_bytes())
    chats = [
        {
            "id": "chat-search-1",
            "title": "Alpha Release Chat",
            "preview": "Deploy checklist ready",
            "unread": False,
            "unread_count": 0,
            "ts": "2026-12-13T09:02:00Z",
            "folder_id": None,
            "members": [
                {"id": ACCOUNT, "name": "Synthetic User"},
                {"id": f"8:orgid:{SAM}", "name": "Sam Sample"},
            ],
            "muted": False,
            "thread_type": "chat",
            "team_name": "",
            "last_id": "m2",
            "last_sender": "Sam Sample",
        },
        {
            "id": "chat-search-2",
            "title": "Beta Design Chat",
            "preview": "New icon mockups",
            "unread": False,
            "unread_count": 0,
            "ts": "2026-12-13T09:00:00Z",
            "folder_id": None,
            "members": [
                {"id": ACCOUNT, "name": "Synthetic User"},
                {"id": "8:orgid:alex-2", "name": "Alex Rivera"},
            ],
            "muted": False,
            "thread_type": "chat",
            "team_name": "",
            "last_id": "m3",
            "last_sender": "Alex Rivera",
        },
    ]
    msgs_1 = [
        {
            "id": "m1",
            "chat_id": "chat-search-1",
            "sender_name": "Sam Sample",
            "sender_id": f"8:orgid:{SAM}",
            "html": "<p>Morning standup notes</p><table><tr><th>Topic</th><th>Owner</th></tr>"
                    "<tr><td><p>Schedule</p></td><td><p>Casey</p></td></tr></table>",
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
        {
            "id": "m2",
            "chat_id": "chat-search-1",
            "sender_name": "Sam Sample",
            "sender_id": f"8:orgid:{SAM}",
            "html": "<p>Deploy checklist ready</p>",
            "arrival": "2026-12-13T09:15:00Z",
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "compose_time": "2026-12-13T09:15:00Z",
            "properties": None,
        },
    ]
    msgs_2 = [
        {
            "id": "m3",
            "chat_id": "chat-search-2",
            "sender_name": "Alex Rivera",
            "sender_id": "8:orgid:alex-2",
            "html": "<p>New icon mockups</p>",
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
    ]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / "chat-search-1.json").write_text(json.dumps(msgs_1))
    (dir_path / "messages" / "chat-search-2.json").write_text(json.dumps(msgs_2))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    for cid, msgs in [("chat-search-1", msgs_1), ("chat-search-2", msgs_2)]:
        name = "chat-" + hashlib.sha256(cid.encode()).hexdigest() + ".json"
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
            [BIN, "--teams", "--teams-inspector-tab", "search",
             "--no-local-server", "--scene", "session", "--settle", "--realtime",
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

        mid1 = "msg_teams" + hashlib.sha256(b"chat-search-1\nm1").hexdigest()[:24]
        mid2 = "msg_teams" + hashlib.sha256(b"chat-search-1\nm2").hexdigest()[:24]
        sid1 = f"ses_teams{hashlib.sha256(b'chat-search-1').hexdigest()[:24]}"
        sid2 = f"ses_teams{hashlib.sha256(b'chat-search-2').hexdigest()[:24]}"

        close = {"t": 0.5, "type": "tap", "key": "teams-inspector-toggle", "wait_s": 10}
        closed = run_case("inspector-closed", [close, {"t": 1.1, "type": "mark", "name": "closed"}], syn, cache)
        assert "teams-inspector-toggle" in keys_of(closed) and "side-resize" not in keys_of(closed)
        assert "teams-search-input" not in keys_of(closed)
        table, = [e["path"] for e in closed["elements"] if e.get("role") == "table" and mid1 in e["path"]]
        cells = {e["text"]: e["rect"] for e in closed["elements"]
                 if e.get("role") == "text" and e["path"].startswith(table + "/")}
        assert cells["Topic"][0] == cells["Schedule"][0] < cells["Owner"][0] == cells["Casey"][0]
        assert cells["Topic"][1] == cells["Owner"][1] < cells["Schedule"][1] == cells["Casey"][1]
        photos = [e for e in closed["elements"] if e.get("label") == "Profile photo"]
        assert any(e["rect"][2] == 16 for e in photos), "Missing cached chat photo"
        assert any(e.get("key") == "teams-avatar" for e in photos), "Missing sender photo"
        reopened = run_case("inspector-reopened", [
            close,
            dict(close, t=1.0),
            {"t": 1.5, "type": "move", "key": f"teams-menu-{mid2}"},
            {"t": 2.0, "type": "mark", "name": "open"},
        ], syn, cache)
        elements = {e.get("key"): e for e in reopened["elements"]}
        assert "teams-search-input" in elements
        x, y, width, height = elements["panel"]["rect"]
        right = elements["teams-inspector-frame"]
        assert right["rect"][0] > x + width and right["radius"] > 0, "Inspector must be a separate card"
        assert "side-resize" in elements and right["rect"][2] > 0 and right["rect"][0] + right["rect"][2] <= reopened["viewport"][0]
        assert elements[f"teams-actions-{mid2}"]["opacity"] == 1
        assert elements[f"teams-quick-{mid2}"]["opacity"] == 1
        assert elements[f"teams-actions-{mid1}"]["opacity"] == 0
        assert elements[f"teams-quick-{mid1}"]["opacity"] == 0
        print("PASS cached chat and sender photos, inspector closes and reopens on Search as a separate card")

        t_msg = run_case(
            "01-search-message-highlight",
            [
                {"t": 0.5, "type": "click", "key": "teams-search-input", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": "deploy"},
                {"t": 1.3, "type": "tap", "key": f"teams-search-msg-{mid2}", "wait_s": 10},
                {"t": 1.8, "type": "mark", "name": "highlighted"},
            ],
            syn,
            cache,
        )
        km = keys_of(t_msg)
        tm = all_text(t_msg)
        assert f"teams-search-msg-{mid2}" in km, f"Expected deploy message match in {sorted(k for k in km if 'search' in k)}"
        assert f"teams-search-msg-{mid1}" not in km, "Non-matching message should be filtered out"
        assert "Messages (1)" in tm, f"Expected Messages (1) count in text"
        assert f"teams-search-highlight-{mid2}" in km, "Clicking message match should highlight it"
        print("PASS typing query filters messages and clicking match highlights message")

        t_clear = run_case(
            "02-search-clear",
            [
                {"t": 0.5, "type": "click", "key": "teams-search-input", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": "deploy"},
                {"t": 1.3, "type": "tap", "key": "teams-search-clear", "wait_s": 10},
                {"t": 1.8, "type": "mark", "name": "cleared"},
            ],
            syn,
            cache,
        )
        kc = keys_of(t_clear)
        tc = all_text(t_clear)
        assert f"teams-search-chat-{sid1}" in kc and f"teams-search-chat-{sid2}" in kc, "Clearing search should restore both chats"
        assert "Chats (2)" in tc, "Expected Chats (2) after clear"
        assert f"teams-search-highlight-{mid2}" not in kc, "Clearing search should clear highlight"
        print("PASS clearing query restores all chats and clears highlight")

        t_switch = run_case(
            "03-search-chat-switch",
            [
                {"t": 0.5, "type": "click", "key": "teams-search-input", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": "Beta"},
                {"t": 1.3, "type": "tap", "key": f"teams-search-chat-{sid2}", "wait_s": 10},
                {"t": 2.0, "type": "mark", "name": "switched"},
            ],
            syn,
            cache,
        )
        ts = all_text(t_switch)
        assert "New icon mockups" in ts, f"Expected Beta Design Chat message after clicking chat result"
        print("PASS clicking chat match switches active chat")

    print("ALL SEARCH E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
