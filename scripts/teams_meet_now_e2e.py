#!/usr/bin/env python3
import datetime
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("MEET_NOW_PROOF_OUT", "target/meet-now-proof"))
CHAT = "chat-meet-now-1"
MEET_URL = "https://graph.microsoft.com/v1.0/me/onlineMeetings"
JOIN = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_test%40thread.v2/0?context=%7b%22Tid%22%3a%22synthetic%22%7d"


def fixture(root, status=201):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(CHAT, "Meet Now Proof")]
    messages = {CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Hello</p>")]}
    fx.seed(syn, cache, chats, messages)
    fx.graph_fixture(syn, "online-meeting", {"id": "meeting-1", "subject": "Meet now", "joinWebUrl": JOIN}, status)
    return syn, cache, outbound


def external_of(path):
    if not path.exists():
        return []
    return [{"kind": row.get("kind"), "url": row.get("url")} for row in map(json.loads, [line for line in path.read_text().splitlines() if line.strip()])]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        outbound.write_text("")
        ext = root / "meet.external.jsonl"
        tree = fx.run_case(
            "01-meet-now",
            [
                {"t": 0.5, "type": "tap", "key": "teams-calls", "wait_s": 10},
                {"t": 1.2, "type": "tap", "key": "teams-meet-now", "wait_s": 10},
                {"t": 2.6, "type": "tap", "key": "teams-meet-now-copy", "wait_s": 10},
                {"t": 3.4, "type": "tap", "key": "teams-meet-now-open", "wait_s": 10},
                {"t": 4.2, "type": "mark", "name": "joined"},
            ],
            syn, cache, outbound, OUT,
            extra_env={"HARNESS_OPEN_EXTERNAL_LOG": str(ext)},
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-meet-now-result" in keys and "teams-meet-now-link" in keys, keys
        assert "Meet now" in text and JOIN in text, text[:600]
        calls = fx.graph_calls(outbound)
        assert len(calls) == 1 and calls[0]["type"] == "graph", calls
        assert calls[0]["method"] == "POST" and calls[0]["url"] == MEET_URL, calls[0]
        assert calls[0]["authorization"] == "Bearer synthetic-graph", calls[0]
        body = calls[0]["body"]
        assert body["subject"] == "Meet now", body
        start = datetime.datetime.fromisoformat(body["startDateTime"].replace("Z", "+00:00"))
        end = datetime.datetime.fromisoformat(body["endDateTime"].replace("Z", "+00:00"))
        assert (end - start).total_seconds() == 3600, body
        assert body["startDateTime"].endswith("Z") and body["endDateTime"].endswith("Z"), body
        assert external_of(ext) == [
            {"kind": "copy", "url": JOIN},
            {"kind": "openExternal", "url": JOIN},
        ], external_of(ext)
        print("PASS Meet now creates a Graph online meeting, copies its join link and hands off Join")

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root, status=403)
        outbound.write_text("")
        ext = root / "denied.external.jsonl"
        tree = fx.run_case(
            "02-rejected",
            [
                {"t": 0.5, "type": "tap", "key": "teams-calls", "wait_s": 10},
                {"t": 1.2, "type": "tap", "key": "teams-meet-now", "wait_s": 10},
                {"t": 2.8, "type": "mark", "name": "denied"},
            ],
            syn, cache, outbound, OUT,
            extra_env={"HARNESS_OPEN_EXTERNAL_LOG": str(ext)},
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-meet-now-error" in keys and "Teams HTTP 403" in text, (keys, text)
        assert "teams-meet-now-result" not in keys, keys
        assert external_of(ext) == [], external_of(ext)
        print("PASS a rejected Meet now request shows the Graph error without a meeting link")

    print("ALL MEET NOW E2E CHECKS PASSED (2/2)")


if __name__ == "__main__":
    main()
