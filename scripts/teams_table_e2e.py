#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("TABLE_PROOF_OUT", "target/table-proof"))
CHAT = "chat-table-1"


def fixture(root, incoming_html=None):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(CHAT, "Table Chat")]
    messages = {CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", incoming_html or "<p>Ready for the table</p>")]}
    fx.seed(syn, cache, chats, messages)
    return syn, cache, outbound


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    expected = (
        "<table><tr><th>Column 1</th><th>Column 2</th><th>Column 3</th></tr>"
        + "<tr><td>Cell</td><td>Cell</td><td>Cell</td></tr>" * 2
        + "</table>"
    )
    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        tree = fx.run_case(
            "01-insert-table",
            [
                {"t": 0.6, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 1.0, "type": "tap", "key": "teams-format", "wait_s": 10},
                {"t": 1.4, "type": "tap", "key": "format-table", "wait_s": 10},
                {"t": 1.8, "type": "click", "key": "format-table-cols", "wait_s": 10},
                {"t": 2.0, "type": "key", "name": "a", "cmd": True},
                {"t": 2.2, "type": "type", "text": "3"},
                {"t": 2.8, "type": "tap", "key": "format-table-apply", "wait_s": 10},
                {"t": 3.4, "type": "mark", "name": "inserted"},
                {"t": 3.8, "type": "tap", "key": "submit", "wait_s": 10},
                {"t": 4.8, "type": "mark", "name": "sent"},
            ],
            syn, cache, outbound, OUT,
        )
        _ = tree
        events = [row for row in fx.records(outbound) if "clientmessageid" in row and row.get("chat") == CHAT]
        assert len(events) == 1, events
        event = events[0]
        assert event["messageType"] == "RichText/Html", event
        assert event["text"] == "", event
        assert event["content"] == expected, (event["content"], expected)
        print("PASS inserting an edited 2x3 table sends the exact HTML table")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td), expected)
        tree = fx.run_case("02-render-received-table", [{"t": 0.9, "type": "mark", "name": "ready"}], syn, cache, outbound, OUT)
        tables = [e for e in tree["elements"] if e.get("role") == "table"]
        assert tables, "Expected the received HTML table to render as a table"
        text = fx.all_text(tree).replace("\u00a0", " ")
        for value in ("Column 1", "Column 2", "Column 3", "Cell"):
            assert value in text, text
        print("PASS a received HTML table round-trips through the table renderer")

    print("ALL TABLE E2E CHECKS PASSED (2/2)")


if __name__ == "__main__":
    main()
