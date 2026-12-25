#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("WORK_LOCATION_PROOF_OUT", "target/work-location-proof"))
CHAT = "chat-work-location"
PRESENCE = "https://graph.microsoft.com/v1.0/me/presence"
SET = PRESENCE + "/setManualLocation"
CLEAR = PRESENCE + "/clearLocation"


def fixture(root, set_status=200):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(CHAT, "Work Location Proof", last="m1")]
    messages = {CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Hello</p>")]}
    fx.seed(syn, cache, chats, messages)
    (syn / "graph-presence.json").write_text(json.dumps({
        "status": 200,
        "body": {"id": "synthetic-account", "availability": "Available", "activity": "Available",
                 "workLocation": {"workLocationType": "remote", "source": "automatic"}},
    }))
    (syn / "graph-work-location-set.json").write_text(json.dumps({"status": set_status, "body": {}}))
    (syn / "graph-work-location-clear.json").write_text(json.dumps({"status": 200, "body": {}}))
    return syn, cache, outbound


def calls(outbound):
    return fx.graph_calls(outbound)


def labels(tree):
    return {e.get("key"): e.get("text") for e in tree["elements"] if e.get("key")}


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        outbound.write_text("")
        tree = fx.run_case(
            "01-read-back",
            [
                {"t": 0.6, "type": "tap", "key": "teams-profile", "wait_s": 10},
                {"t": 1.8, "type": "mark", "name": "loaded"},
            ],
            syn, cache, outbound, OUT,
        )
        assert calls(outbound) == [{"type": "graph", "method": "GET", "url": PRESENCE, "authorization": "Bearer synthetic-graph"}], calls(outbound)
        assert labels(tree).get("teams-work-location") == "Remote", labels(tree)
        print("PASS own status reads the current work location back from Graph", flush=True)

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        outbound.write_text("")
        tree = fx.run_case(
            "02-set-office",
            [
                {"t": 0.6, "type": "tap", "key": "teams-profile", "wait_s": 10},
                {"t": 1.6, "type": "tap", "key": "teams-status-location-office", "wait_s": 10},
                {"t": 2.8, "type": "mark", "name": "set"},
            ],
            syn, cache, outbound, OUT,
        )
        assert calls(outbound) == [
            {"type": "graph", "method": "GET", "url": PRESENCE, "authorization": "Bearer synthetic-graph"},
            {"type": "graph", "method": "POST", "url": SET, "authorization": "Bearer synthetic-graph",
             "body": {"workLocationType": "office"}},
        ], calls(outbound)
        assert labels(tree).get("teams-work-location") == "Office", labels(tree)
        assert "Work location updated" in fx.all_text(tree), fx.all_text(tree)[:400]
        print("PASS setting Office posts the exact setManualLocation body and updates the label", flush=True)

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        outbound.write_text("")
        tree = fx.run_case(
            "03-clear-location",
            [
                {"t": 0.6, "type": "tap", "key": "teams-profile", "wait_s": 10},
                {"t": 1.6, "type": "tap", "key": "teams-status-location-clear", "wait_s": 10},
                {"t": 2.8, "type": "mark", "name": "cleared"},
            ],
            syn, cache, outbound, OUT,
        )
        assert calls(outbound) == [
            {"type": "graph", "method": "GET", "url": PRESENCE, "authorization": "Bearer synthetic-graph"},
            {"type": "graph", "method": "POST", "url": CLEAR, "authorization": "Bearer synthetic-graph"},
        ], calls(outbound)
        assert labels(tree).get("teams-work-location") == "Automatic", labels(tree)
        print("PASS clearing work location posts a bodyless clearLocation request", flush=True)

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root, set_status=403)
        outbound.write_text("")
        tree = fx.run_case(
            "04-set-rejected",
            [
                {"t": 0.6, "type": "tap", "key": "teams-profile", "wait_s": 10},
                {"t": 1.6, "type": "tap", "key": "teams-status-location-timeoff", "wait_s": 10},
                {"t": 2.8, "type": "mark", "name": "rejected"},
            ],
            syn, cache, outbound, OUT,
        )
        assert calls(outbound)[-1] == {"type": "graph", "method": "POST", "url": SET,
                                       "authorization": "Bearer synthetic-graph", "body": {"workLocationType": "timeOff"}}, calls(outbound)
        assert labels(tree).get("teams-work-location") == "Remote", labels(tree)
        assert labels(tree).get("teams-work-location-error") == "Teams HTTP 403", labels(tree)
        assert "Work location updated" not in fx.all_text(tree)
        print("PASS a rejected work location write shows the error and keeps the confirmed location", flush=True)

    print("ALL WORK LOCATION E2E CHECKS PASSED (4/4)")


if __name__ == "__main__":
    main()
