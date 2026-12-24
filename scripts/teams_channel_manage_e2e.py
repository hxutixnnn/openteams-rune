#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("CHANNEL_MANAGE_PROOF_OUT", "target/channel-manage-proof"))
CHAT = "chat-channel-manage-1"
TEAM = "00000000-0000-0000-0000-0000000000d3"
CHANNEL = "general-channel"
BASE = "https://graph.microsoft.com/beta"


def fixture(root, create_channel_status=200):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(CHAT, "Manage Proof")]
    messages = {CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Hello</p>")]}
    fx.seed(syn, cache, chats, messages)
    fx.graph_fixture(syn, "teams", {"value": [{"id": TEAM, "displayName": "Engineering"}]})
    fx.graph_fixture(syn, f"channels-{TEAM}", {"value": [{"id": CHANNEL, "displayName": "General"}]})
    fx.graph_fixture(syn, f"posts-{CHANNEL}", {"value": []})
    fx.graph_fixture(syn, "create-team", {"id": "team-new", "displayName": "Product"}, 201)
    fx.graph_fixture(syn, "create-channel", {"id": "channel-new", "displayName": "Design"}, create_channel_status)
    fx.graph_fixture(syn, "rename-channel", {"id": CHANNEL, "displayName": "General Renamed"})
    fx.graph_fixture(syn, "delete-channel", {}, 204)
    return syn, cache, outbound


def open_channels(toggle=0.5, channel=0.9):
    return [
        {"t": toggle, "type": "tap", "key": "teams-channels-toggle", "wait_s": 10},
        {"t": channel, "type": "tap", "key": f"teams-channel-{CHANNEL}", "wait_s": 10},
    ]


def calls(outbound, method):
    return [row for row in fx.graph_calls(outbound) if row["method"] == method]


def field_edit(actions, t, text_value, replace=False):
    actions.append({"t": t, "type": "click", "key": "popup-field-input", "wait_s": 10})
    if replace:
        actions.append({"t": t + 0.2, "type": "key", "name": "a", "cmd": True})
        actions.append({"t": t + 0.35, "type": "type", "text": text_value})
        actions.append({"t": t + 0.85, "type": "tap", "key": "popup-item-save-channel", "wait_s": 10})
    else:
        actions.append({"t": t + 0.25, "type": "type", "text": text_value})
        actions.append({"t": t + 0.9, "type": "tap", "key": "popup-item-save-channel", "wait_s": 10})


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        actions = [{"t": 0.5, "type": "tap", "key": "teams-channels-toggle", "wait_s": 10},
                   {"t": 0.9, "type": "tap", "key": "teams-channels-new-team", "wait_s": 10}]
        field_edit(actions, 1.3, "Product")
        actions.append({"t": 3.4, "type": "mark", "name": "team"})
        tree = fx.run_case("01-create-team", actions, syn, cache, outbound, OUT)
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-team-team-new" in keys and "Product" in text, text
        posts = calls(outbound, "POST")
        assert len(posts) == 1 and posts[0]["url"] == f"{BASE}/teams", posts
        assert posts[0]["body"] == {
            "displayName": "Product",
            "template@odata.bind": "https://graph.microsoft.com/beta/teamsTemplates('standard')",
        }, posts[0]
        print("PASS creating a team sends POST /teams and adds the returned team")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        actions = [{"t": 0.5, "type": "tap", "key": "teams-channels-toggle", "wait_s": 10},
                   {"t": 0.9, "type": "tap", "key": f"teams-new-channel-{TEAM}", "wait_s": 10}]
        field_edit(actions, 1.3, "Design")
        actions.append({"t": 3.4, "type": "mark", "name": "channel"})
        tree = fx.run_case("02-create-channel", actions, syn, cache, outbound, OUT)
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-channel-channel-new" in keys and "Design" in text, text
        posts = calls(outbound, "POST")
        assert len(posts) == 1 and posts[0]["url"] == f"{BASE}/teams/{TEAM}/channels", posts
        assert posts[0]["body"] == {"displayName": "Design"}, posts[0]
        print("PASS creating a channel sends POST channel and adds the returned channel")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        actions = open_channels() + [{"t": 1.9, "type": "tap", "key": "teams-channel-rename", "wait_s": 10}]
        field_edit(actions, 2.4, "General Renamed", replace=True)
        actions.append({"t": 4.4, "type": "mark", "name": "renamed"})
        tree = fx.run_case("03-rename-channel", actions, syn, cache, outbound, OUT)
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert any(e.get("key") == "teams-channel-title" and e.get("text") == "General Renamed" for e in tree["elements"]), text
        assert "General Renamed" in text and f"teams-channel-{CHANNEL}" in keys, text
        patches = calls(outbound, "PATCH")
        assert len(patches) == 1 and patches[0]["url"] == f"{BASE}/teams/{TEAM}/channels/{CHANNEL}", patches
        assert patches[0]["body"] == {"displayName": "General Renamed"}, patches[0]
        print("PASS renaming a channel sends PATCH and refreshes the dialog and sidebar")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        actions = open_channels() + [
            {"t": 1.9, "type": "tap", "key": "teams-channel-delete", "wait_s": 10},
            {"t": 2.4, "type": "tap", "key": "popup-item-confirm-delete-channel", "wait_s": 10},
            {"t": 3.8, "type": "mark", "name": "deleted"},
        ]
        tree = fx.run_case("04-delete-channel", actions, syn, cache, outbound, OUT)
        keys = fx.keys_of(tree)
        assert "teams-channel-dialog" not in keys, keys
        assert f"teams-channel-{CHANNEL}" not in keys, keys
        deletes = calls(outbound, "DELETE")
        assert len(deletes) == 1 and deletes[0]["url"] == f"{BASE}/teams/{TEAM}/channels/{CHANNEL}", deletes
        print("PASS deleting a channel confirms, sends DELETE and removes it from the sidebar")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td), create_channel_status=403)
        outbound.write_text("")
        actions = [{"t": 0.5, "type": "tap", "key": "teams-channels-toggle", "wait_s": 10},
                   {"t": 0.9, "type": "tap", "key": f"teams-new-channel-{TEAM}", "wait_s": 10}]
        field_edit(actions, 1.3, "Design")
        actions.append({"t": 3.3, "type": "mark", "name": "denied"})
        tree = fx.run_case("05-manage-error", actions, syn, cache, outbound, OUT)
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-channel-channel-new" not in keys, keys
        assert "Could not update the channel" in text and "Teams HTTP 403" in text, text
        print("PASS a rejected channel create shows the failure toast")

    print("ALL CHANNEL MANAGE E2E CHECKS PASSED (5/5)")


if __name__ == "__main__":
    main()
