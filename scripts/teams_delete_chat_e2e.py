#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("DELETE_CHAT_PROOF_OUT", "target/delete-chat-proof"))
CHAT = "19:delete-chat@thread.v2"
OTHER = "19:keep-chat@thread.v2"
URL = "https://graph.microsoft.com/v1.0/chats/19%3Adelete-chat%40thread.v2"


def fixture(root, status=204):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(CHAT, "Delete Chat", last="m1"), fx.chat(OTHER, "Keep Chat", ts="2026-12-13T08:00:00Z", last="m2")]
    messages = {
        CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Goodbye</p>")],
        OTHER: [fx.message(OTHER, "m2", fx.SAM, "Sam Sample", "<p>Still here</p>")],
    }
    fx.seed(syn, cache, chats, messages)
    fx.graph_fixture(syn, "delete-chat", {}, status)
    outbound.write_text("")
    return syn, cache, outbound


def menu_actions():
    return [
        {"t": 0.9, "type": "click", "key": "ib-" + fx.sid(CHAT), "button": "secondary", "wait_s": 10},
        {"t": 1.5, "type": "click", "key": "popup-item-delete-chat", "wait_s": 10},
        {"t": 3.6, "type": "mark", "name": "deleted"},
    ]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        tree = fx.run_case("01-delete-chat", menu_actions(), syn, cache, outbound, OUT)
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "Delete Chat" not in text and "ib-" + fx.sid(CHAT) not in keys, text[:500]
        assert "ib-" + fx.sid(OTHER) in keys and "Chat deleted" in text, text[:500]
        calls = fx.graph_calls(outbound)
        assert calls == [{
            "type": "graph",
            "method": "DELETE",
            "url": URL,
            "authorization": "Bearer synthetic-graph",
        }], calls
        chats = [chat["id"] for chat in json.loads((cache / "chats.json").read_text())["payload"]]
        assert CHAT not in chats and OTHER in chats, chats
        print("PASS Delete chat sends the Graph DELETE request and removes the chat locally")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td), status=403)
        tree = fx.run_case("02-delete-denied", menu_actions(), syn, cache, outbound, OUT)
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "Could not delete chat" in text and "Teams HTTP 403" in text, text[:600]
        assert "ib-" + fx.sid(CHAT) in keys and "Chat deleted" not in text, text[:600]
        calls = fx.graph_calls(outbound)
        assert calls == [{
            "type": "graph",
            "method": "DELETE",
            "url": URL,
            "authorization": "Bearer synthetic-graph",
        }], calls
        print("PASS a rejected Graph chat delete reports the permission error and keeps the chat")

    print("ALL DELETE CHAT E2E CHECKS PASSED (2/2)")


if __name__ == "__main__":
    main()
