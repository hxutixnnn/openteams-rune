#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("SHORTCUTS_PROOF_OUT", "target/shortcuts-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [
        {
            "id": "chat-shortcuts-1",
            "title": "Shortcuts Team",
            "preview": "Shipped the draft",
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
            "last_id": "m2",
            "last_sender": "Synthetic User",
        },
    ]
    msgs = [
        {
            "id": "m1",
            "chat_id": "chat-shortcuts-1",
            "sender_name": "Sam Sample",
            "sender_id": "8:orgid:sam-1",
            "html": "<p>Can you check the roadmap doc?</p>",
            "arrival": "2026-12-13T09:04:00Z",
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "compose_time": "2026-12-13T09:04:00Z",
            "properties": None,
        },
        {
            "id": "m2",
            "chat_id": "chat-shortcuts-1",
            "sender_name": "Synthetic User",
            "sender_id": ACCOUNT,
            "html": "<p>Shipped the draft</p>",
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
    (dir_path / "messages" / "chat-shortcuts-1.json").write_text(json.dumps(msgs))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    name = "chat-" + hashlib.sha256(b"chat-shortcuts-1").hexdigest() + ".json"
    (cache_path / name).write_text(json.dumps(envelope(msgs)))
    (cache_path / "chats.json").write_text(json.dumps(envelope(chats)))
    (cache_path / "folders.json").write_text(json.dumps(envelope([])))


def seed_slash_edit(dir_path, cache_path):
    seed(dir_path, cache_path)
    chat_id = "chat-shortcuts-1"
    messages_path = dir_path / "messages" / f"{chat_id}.json"
    messages = json.loads(messages_path.read_text())
    messages[-1]["html"] = "<p>/away</p>"
    messages_path.write_text(json.dumps(messages))
    name = "chat-" + hashlib.sha256(chat_id.encode()).hexdigest() + ".json"
    cache_file = cache_path / name
    envelope = json.loads(cache_file.read_text())
    envelope["payload"] = messages
    cache_file.write_text(json.dumps(envelope))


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


def keys_of(tree):
    return {e.get("key") for e in tree.get("elements", []) if e.get("key")}


def all_text(tree):
    return " ".join((e.get("text") or "") for e in tree.get("elements", []))


def rect_of(tree, key):
    for element in tree.get("elements", []):
        if element.get("key") == key:
            return element["rect"]
    raise AssertionError(f"Missing element {key}")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn = tmp / "syn"
        cache = tmp / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        seed(syn, cache)

        t_edit = run_case(
            "01-up-edits-last-own",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "key", "name": "Up"},
                {"t": 1.3, "type": "mark", "name": "editing"},
            ],
            syn,
            cache,
        )
        assert "teams-edit-banner" in keys_of(t_edit), f"Expected teams-edit-banner: {sorted(k for k in keys_of(t_edit) if 'teams' in k)}"
        assert "Editing message" in all_text(t_edit), "Expected Editing message banner text"
        print("PASS Up in empty composer opens edit mode on last own message")

        t_edit_esc = run_case(
            "02-esc-cancels-edit",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "key", "name": "Up"},
                {"t": 1.3, "type": "key", "name": "Escape"},
                {"t": 1.7, "type": "mark", "name": "cancelled"},
            ],
            syn,
            cache,
        )
        assert "teams-edit-banner" not in keys_of(t_edit_esc), "Escape should cancel active edit banner"
        print("PASS Escape cancels active edit banner cleanly")

        t_search = run_case(
            "03-cmd-f-opens-search",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "key", "name": "f", "cmd": True},
                {"t": 1.3, "type": "type", "text": "roadmap"},
                {"t": 1.7, "type": "mark", "name": "searched"},
            ],
            syn,
            cache,
        )
        assert "teams-search-input" in keys_of(t_search), f"Expected teams-search-input: {sorted(k for k in keys_of(t_search) if 'search' in k)}"
        assert "Messages (1)" in all_text(t_search), f"Expected Messages (1) in search results"
        print("PASS Cmd+F opens and focuses Inspector Search")

        t_reply = run_case(
            "04-reply-shortcut-and-esc",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "key", "name": "r", "alt": True},
                {"t": 1.3, "type": "mark", "name": "replying"},
            ],
            syn,
            cache,
        )
        assert "teams-reply-banner" in keys_of(t_reply), f"Expected teams-reply-banner: {sorted(k for k in keys_of(t_reply) if 'reply' in k)}"
        assert "Replying to Sam Sample" in all_text(t_reply), "Expected Replying to Sam Sample banner"
        print("PASS Alt+R opens reply banner for latest incoming message")

        t_focus = run_case(
            "05-cmd-r-focuses-composer",
            [
                {"t": 0.5, "type": "click", "key": "teams-sidebar-filter-input", "wait_s": 10},
                {"t": 0.9, "type": "key", "name": "r", "cmd": True},
                {"t": 1.3, "type": "type", "text": "From shortcut"},
                {"t": 1.8, "type": "mark", "name": "focused"},
            ],
            syn,
            cache,
        )
        prompt = next(element for element in t_focus["elements"] if element.get("key") == "prompt")
        assert prompt.get("focused") is True, prompt
        assert "From shortcut" in (prompt.get("text") or ""), prompt
        print("PASS Cmd+R moves focus from the sidebar filter to the composer")

        react_outbound = tmp / "react-outbound.jsonl"
        t_react = run_case(
            "06-cmd-alt-r-reacts-to-latest",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "key", "name": "r", "cmd": True, "alt": True},
                {"t": 1.8, "type": "mark", "name": "reacted"},
            ],
            syn,
            cache,
            react_outbound,
        )
        reactions = [json.loads(line) for line in react_outbound.read_text().splitlines() if line.strip()]
        reactions = [event for event in reactions if event.get("type") == "reaction"]
        assert reactions == [{"type": "reaction", "action": "add", "chat": "chat-shortcuts-1", "messageId": "m2", "key": "like"}], reactions
        mid = "msg_teams" + hashlib.sha256(b"chat-shortcuts-1\nm2").hexdigest()[:24]
        assert f"teams-pill-{mid}-like" in keys_of(t_react), sorted(key for key in keys_of(t_react) if "reaction" in key or "pill" in key)
        print("PASS Cmd+Alt+R adds a like reaction to the latest message")

        edit_syn = tmp / "edit-syn"
        edit_cache = tmp / "edit-cache"
        edit_cache.mkdir()
        seed_slash_edit(edit_syn, edit_cache)
        t_edit_slash = run_case(
            "07-edit-mode-suppresses-slash",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "key", "name": "Up"},
                {"t": 1.4, "type": "mark", "name": "editing"},
            ],
            edit_syn,
            edit_cache,
        )
        assert "teams-edit-banner" in keys_of(t_edit_slash)
        assert "teams-slash-popover" not in keys_of(t_edit_slash)
        prompt = next(element for element in t_edit_slash["elements"] if element.get("key") == "prompt")
        assert (prompt.get("text") or "") == "/away", prompt
        print("PASS slash commands stay suppressed while editing a message")

        modal_outbound = tmp / "modal-react-outbound.jsonl"
        t_modal = run_case(
            "08-modal-blocks-reaction-shortcut",
            [
                {"t": 0.5, "type": "click", "key": "teams-profile", "wait_s": 10},
                {"t": 1.2, "type": "key", "name": "r", "cmd": True, "alt": True},
                {"t": 1.8, "type": "mark", "name": "modal"},
            ],
            syn,
            cache,
            modal_outbound,
        )
        assert "teams-status-submit" in keys_of(t_modal), sorted(key for key in keys_of(t_modal) if "status" in key)
        modal_calls = [json.loads(line) for line in modal_outbound.read_text().splitlines() if line.strip()] if modal_outbound.exists() else []
        assert not [call for call in modal_calls if call.get("type") == "reaction"], modal_calls
        print("PASS Cmd+Alt+R does not react behind a modal dialog")

        t_list = run_case(
            "09-teams-shortcut-list",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": "/settings"},
                {"t": 1.5, "type": "key", "name": "Enter"},
                {"t": 2.4, "type": "tap", "key": "settings-nav-shortcuts", "wait_s": 10},
                {"t": 3.2, "type": "mark", "name": "shortcut-list"},
            ],
            syn,
            cache,
        )
        assert "settings-shortcuts-teams" in keys_of(t_list), sorted(key for key in keys_of(t_list) if "shortcut" in key)
        listing = all_text(t_list)
        for label in ("Start new chat", "Go to compose box", "Expand compose box", "Reply to the last message", "React to the last message", "Bold", "Insert link"):
            assert label in listing, label
        assert "⌘T / Ctrl+T; ⌘N / Ctrl+N" in listing and "⌘R / Ctrl+R" in listing and "⌥⌘R / Ctrl+Alt+R" in listing
        print("PASS Settings lists the Teams chords and formatting shortcuts")

        t_new = run_case(
            "10-cmd-n-opens-new-chat",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "key", "name": "n", "cmd": True},
                {"t": 1.5, "type": "mark", "name": "new-chat"},
            ],
            syn,
            cache,
        )
        assert "new-chat-card" in keys_of(t_new), sorted(k for k in keys_of(t_new) if "new-chat" in k)
        card = next((e for e in t_new["elements"] if e.get("key") == "new-chat-card"), {})
        query = next((e for e in t_new["elements"] if e.get("key") == "new-chat-query"), {})
        assert card.get("role") == "dialog" and query.get("role") == "textbox", (card, query)
        t_new_tab = run_case(
            "10b-cmd-t-opens-new-chat",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "key", "name": "t", "cmd": True},
                {"t": 1.5, "type": "mark", "name": "new-chat-tab"},
            ],
            syn,
            cache,
        )
        card = next((e for e in t_new_tab["elements"] if e.get("key") == "new-chat-card"), {})
        query = next((e for e in t_new_tab["elements"] if e.get("key") == "new-chat-query"), {})
        assert card.get("role") == "dialog" and query.get("role") == "textbox", (card, query)
        print("PASS Cmd+T and Cmd+N open the Teams New chat dialog")

        baseline = run_case("11a-zoom-baseline", [{"t": 0.8, "type": "mark", "name": "baseline"}], syn, cache)
        zoomed = run_case(
            "11b-zoom-in",
            [
                {"t": 0.4, "type": "key", "name": "=", "cmd": True},
                {"t": 0.7, "type": "key", "name": "=", "cmd": True},
                {"t": 1.2, "type": "mark", "name": "zoomed-in"},
            ],
            syn,
            cache,
        )
        zoomed_out = run_case(
            "11c-zoom-out",
            [
                {"t": 0.4, "type": "key", "name": "=", "cmd": True},
                {"t": 0.7, "type": "key", "name": "=", "cmd": True},
                {"t": 1.0, "type": "key", "name": "-", "cmd": True},
                {"t": 1.5, "type": "mark", "name": "zoomed-out"},
            ],
            syn,
            cache,
        )
        reset = run_case(
            "11d-zoom-reset",
            [
                {"t": 0.4, "type": "key", "name": "=", "cmd": True},
                {"t": 0.7, "type": "key", "name": "=", "cmd": True},
                {"t": 1.0, "type": "key", "name": "0", "cmd": True},
                {"t": 1.5, "type": "mark", "name": "reset"},
            ],
            syn,
            cache,
        )
        base_width = rect_of(baseline, "zoomed")[2]
        zoom_width = rect_of(zoomed, "zoomed")[2]
        out_width = rect_of(zoomed_out, "zoomed")[2]
        assert zoom_width < out_width < base_width, (base_width, zoom_width, out_width)
        assert all(abs(a - b) < 0.01 for a, b in zip(rect_of(reset, "zoomed"), rect_of(baseline, "zoomed")))
        print("PASS Cmd+=, Cmd+-, and Cmd+0 zoom and reset the Teams window")

        t_zoom_menu = run_case(
            "12-settings-zoom-menu",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.9, "type": "type", "text": "/settings"},
                {"t": 1.5, "type": "key", "name": "Enter"},
                {"t": 2.2, "type": "tap", "key": "settings-nav-appearance", "wait_s": 10},
                {"t": 3.0, "type": "tap", "key": "settings-zoom-select-trigger", "wait_s": 10},
                {"t": 3.8, "type": "mark", "name": "zoom-menu"},
            ],
            syn,
            cache,
        )
        assert "settings-zoom-select-trigger" in keys_of(t_zoom_menu)
        assert "popup-item-125" in keys_of(t_zoom_menu), sorted(k for k in keys_of(t_zoom_menu) if "popup" in k)
        print("PASS Settings Appearance offers Teams zoom levels")

    print("ALL SHORTCUTS E2E CHECKS PASSED (12/12)")


if __name__ == "__main__":
    main()
