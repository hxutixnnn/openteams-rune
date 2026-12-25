#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile
from urllib.parse import quote

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("CHAT_TABS_PROOF_OUT", "target/chat-tabs-proof"))
CHAT = "19:chat-tabs-proof-1@thread.v2"
ESCAPED = quote(CHAT, safe="")
BASE = "https://graph.microsoft.com/v1.0"
TABS_URL = f"{BASE}/chats/{ESCAPED}/tabs?$expand=teamsApp"
APPS_URL = f"{BASE}/chats/{ESCAPED}/installedApps?$expand=teamsAppDefinition"
ADD_URL = f"{BASE}/chats/{ESCAPED}/tabs"


def fixture(root, tabs_status=200, apps_status=200, add_status=201):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(CHAT, "Tabs Proof")]
    messages = {CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Hello</p>")]}
    fx.seed(syn, cache, chats, messages)
    fx.graph_fixture(syn, "chat-tabs", {"value": [{
        "id": "tab-existing",
        "displayName": "Existing Tab",
        "webUrl": "https://teams.microsoft.com/l/entity/com.microsoft.teamspace.tab.web/existing",
        "teamsApp": {"id": "com.microsoft.teamspace.tab.web", "displayName": "Website"},
    }]}, tabs_status)
    fx.graph_fixture(syn, "chat-installed-apps", {"value": [
        {"id": "install-1", "teamsAppDefinition": {"teamsAppId": "app-notes", "displayName": "OneNote"}},
        {"id": "install-2", "teamsAppDefinition": {"teamsAppId": "app-docs", "displayName": "Docs"}},
    ]}, apps_status)
    fx.graph_fixture(syn, "chat-tab-add", {
        "id": "tab-new",
        "displayName": "OneNote",
        "webUrl": "https://teams.microsoft.com/l/entity/app-notes/tab-new",
        "teamsApp": {"id": "app-notes", "displayName": "OneNote"},
    }, add_status)
    return syn, cache, outbound


def open_tabs(t=0.6):
    return [{"t": t, "type": "tap", "key": "teams-chat-add-tab", "wait_s": 10}]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        outbound.write_text("")
        tree = fx.run_case(
            "01-load",
            open_tabs() + [{"t": 1.8, "type": "mark", "name": "loaded"}],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-chat-tabs" in keys and "teams-chat-tab-tab-existing" in keys, keys
        assert "teams-chat-app-app-notes" in keys and "teams-chat-app-app-docs" in keys, keys
        assert "Existing Tab" in text and "OneNote" in text and "Docs" in text, text
        calls = fx.graph_calls(outbound)
        assert [f"{call['method']} {call['url']}" for call in calls] == [
            f"GET {TABS_URL}",
            f"GET {APPS_URL}",
        ], calls
        assert all(call["authorization"] == "Bearer synthetic-graph" for call in calls), calls
        print("PASS opening Add a tab lists the chat tabs and installed apps with exact Graph requests")

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        outbound.write_text("")
        tree = fx.run_case(
            "02-add",
            open_tabs() + [
                {"t": 1.8, "type": "tap", "key": "teams-chat-tab-add-app-notes", "wait_s": 10},
                {"t": 3.0, "type": "mark", "name": "added"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-chat-tab-tab-new" in keys and "teams-chat-tab-added" in keys, keys
        assert "Added tab: OneNote" in text, text
        posts = [call for call in fx.graph_calls(outbound) if call["method"] == "POST"]
        assert posts == [{
            "type": "graph",
            "method": "POST",
            "url": ADD_URL,
            "authorization": "Bearer synthetic-graph",
            "body": {"teamsApp@odata.bind": f"{BASE}/appCatalogs/teamsApps/app-notes"},
        }], posts
        print("PASS adding a tab posts the exact teamsApp binding and shows the returned tab")

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root, add_status=400)
        outbound.write_text("")
        tree = fx.run_case(
            "03-rejected",
            open_tabs() + [
                {"t": 1.8, "type": "tap", "key": "teams-chat-tab-add-app-notes", "wait_s": 10},
                {"t": 3.0, "type": "mark", "name": "denied"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-chat-tabs-error" in keys and "Teams HTTP 400" in text, (keys, text)
        assert "teams-chat-tab-added" not in keys, keys
        print("PASS a rejected tab request shows the Graph error without a false success")

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root, tabs_status=403)
        outbound.write_text("")
        tree = fx.run_case(
            "04-load-error",
            open_tabs() + [{"t": 1.8, "type": "mark", "name": "loaded"}],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-chat-tabs-error" in keys and "Teams HTTP 403" in text, (keys, text)
        assert "teams-chat-tab-tab-existing" not in keys, keys
        print("PASS a rejected tab list shows the Graph error state")

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        outbound.write_text("")
        tree = fx.run_case(
            "05-close",
            open_tabs() + [
                {"t": 1.8, "type": "tap", "key": "teams-chat-tabs-close", "wait_s": 10},
                {"t": 2.6, "type": "mark", "name": "closed"},
            ],
            syn, cache, outbound, OUT,
        )
        assert "teams-chat-tabs" not in fx.keys_of(tree), fx.keys_of(tree)
        assert "teams-chat-add-tab" in fx.keys_of(tree), fx.keys_of(tree)
        print("PASS closing the tab dialog returns to the chat")

    print("ALL CHAT TABS E2E CHECKS PASSED (5/5)")


if __name__ == "__main__":
    main()
