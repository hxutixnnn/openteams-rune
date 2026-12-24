#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("CHAT_LIST_PROOF_OUT", "target/chat-list-proof"))
ALPHA = "chat-list-alpha"
BETA = "chat-list-beta"
MEETING = "19:meeting_weekly@thread.v2"


def fixture(root):
    syn, cache = root / "syn", root / "cache"
    chats = [
        fx.chat(ALPHA, "Alpha Team"),
        fx.chat(BETA, "Beta Group"),
        fx.chat(MEETING, "Weekly Sync", thread_type="meeting", last="m3"),
    ]
    messages = {
        ALPHA: [fx.message(ALPHA, "m1", fx.SAM, "Sam Sample", "<p>Alpha note</p>")],
        BETA: [fx.message(BETA, "m2", fx.SAM, "Sam Sample", "<p>Beta note</p>")],
        MEETING: [fx.message(MEETING, "m3", fx.SAM, "Sam Sample", "<p>Meeting note</p>")],
    }
    fx.seed(syn, cache, chats, messages)
    return syn, cache, root / "outbound.jsonl"


def click(t, key, secondary=False):
    action = {"t": t, "type": "click", "key": key, "wait_s": 10}
    if secondary:
        action["button"] = "secondary"
    return action


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        initial = fx.run_case("01-meeting-chat", [{"t": 0.9, "type": "mark", "name": "ready"}], syn, cache, outbound, OUT)
        keys, text = fx.keys_of(initial), fx.all_text(initial)
        assert f"ib-{fx.sid(ALPHA)}" in keys and f"ib-{fx.sid(BETA)}" in keys and f"ib-{fx.sid(MEETING)}" in keys, keys
        assert f"teams-meeting-badge-{fx.sid(MEETING)}" in keys, sorted(key for key in keys if "meeting" in key)
        assert f"teams-meeting-badge-{fx.sid(ALPHA)}" not in keys, keys
        assert "Meeting chat" in text, text
        assert "teams-hidden-section" not in keys, keys
        print("PASS meeting chats are labelled in the sidebar")

        hidden = fx.run_case(
            "02-hide-chat",
            [
                click(1.0, f"ib-{fx.sid(ALPHA)}", secondary=True),
                click(1.4, "popup-item-hide-chat"),
                {"t": 2.2, "type": "mark", "name": "hidden"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(hidden), fx.all_text(hidden)
        assert f"ib-{fx.sid(ALPHA)}" not in keys, keys
        assert "teams-hidden-section" in keys and "teams-hidden-header" in keys, keys
        assert f"teams-hidden-{fx.sid(ALPHA)}" in keys and f"teams-unhide-{fx.sid(ALPHA)}" in keys, keys
        assert "Hidden chats" in text and "Unhide" in text, text
        saved = json.loads((cache / "teams_hidden_chats.json").read_text())["payload"]
        assert saved == [ALPHA], saved
        print("PASS hiding a chat removes its row and lists it under Hidden chats with Unhide")

        persisted = fx.run_case("03-hidden-persists", [{"t": 0.9, "type": "mark", "name": "reopened"}], syn, cache, outbound, OUT)
        keys = fx.keys_of(persisted)
        assert f"ib-{fx.sid(ALPHA)}" not in keys and f"teams-hidden-{fx.sid(ALPHA)}" in keys, keys
        print("PASS a hidden chat stays hidden after reopening")

        shown = fx.run_case(
            "04-unhide-chat",
            [
                click(1.0, f"teams-unhide-{fx.sid(ALPHA)}"),
                {"t": 2.0, "type": "mark", "name": "shown"},
            ],
            syn, cache, outbound, OUT,
        )
        keys = fx.keys_of(shown)
        assert f"ib-{fx.sid(ALPHA)}" in keys and f"teams-hidden-section" not in keys, keys
        saved = json.loads((cache / "teams_hidden_chats.json").read_text())["payload"]
        assert saved == [], saved
        print("PASS Unhide restores the chat row and clears Hidden chats")

    print("ALL CHAT LIST E2E CHECKS PASSED (4/4)")


if __name__ == "__main__":
    main()
