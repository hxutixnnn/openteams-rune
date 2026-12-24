#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("PRESENCE_WATCH_PROOF_OUT", "target/presence-watch-proof"))
CHAT = "chat-watch-1"


def fixture(root):
    syn, cache = root / "syn", root / "cache"
    chats = [fx.chat(CHAT, "Ada Example", members=[
        {"id": fx.ACCOUNT, "name": "Synthetic User"},
        {"id": fx.ADA, "name": "Ada Example"},
    ])]
    messages = {CHAT: [fx.message(CHAT, "m1", fx.ADA, "Ada Example", "<p>Working on the update</p>")]}
    fx.seed(syn, cache, chats, messages)
    (syn / "search-People-0.json").write_text(json.dumps({"EntitySets": []}))
    return syn, cache, root / "outbound.jsonl"


def presence_payload(availability):
    return {
        "resourceType": "PresenceUpdate",
        "resource": {"mri": fx.ADA, "availability": availability},
    }


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        tree = fx.run_case(
            "01-watch-person",
            [
                {"t": 1.0, "type": "click", "key": "teams-avatar", "wait_s": 10},
                {"t": 1.8, "type": "tap", "key": "teams-profile-watch", "wait_s": 10},
                {"t": 2.6, "type": "mark", "name": "watching"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-profile-card" in keys and "teams-profile-watch" in keys, keys
        assert "Cancel notify when available" in text, text
        saved = json.loads((cache / "teams_watch.json").read_text())["payload"]
        assert saved == {fx.ADA: "Ada Example"}, saved
        print("PASS profile card toggles Notify when available and persists the watch list")

        outbound.write_text("")
        tree = fx.run_case(
            "02-presence-available",
            [{"t": 4.4, "type": "mark", "name": "notified"}],
            syn, cache, outbound, OUT,
            push_payload=presence_payload("Available"),
            delay=1.6,
        )
        records = fx.records(outbound)
        notes = [row for row in records if row.get("type") == "notification"]
        assert len(notes) == 1, records
        note = notes[0]
        assert note["chat"] == fx.ADA and note["messageId"] == fx.ADA, note
        assert note["title"] == "Teams · Available" and note["body"] == "Ada Example is available", note
        assert note["sound"] is True, note
        saved = json.loads((cache / "teams_watch.json").read_text())["payload"]
        assert saved == {}, saved
        print("PASS a realtime Available update fires one notification and clears the watch")

        outbound.write_text("")
        tree = fx.run_case(
            "03-busy-does-not-fire",
            [
                {"t": 1.0, "type": "click", "key": "teams-avatar", "wait_s": 10},
                {"t": 1.8, "type": "tap", "key": "teams-profile-watch", "wait_s": 10},
                {"t": 4.6, "type": "mark", "name": "busy"},
            ],
            syn, cache, outbound, OUT,
            push_payload=presence_payload("Busy"),
            delay=2.0,
        )
        assert [row for row in fx.records(outbound) if row.get("type") == "notification"] == []
        saved = json.loads((cache / "teams_watch.json").read_text())["payload"]
        assert saved == {fx.ADA: "Ada Example"}, saved
        print("PASS a non-Available presence update keeps the watch and fires no notification")

    print("ALL PRESENCE WATCH E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
