#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("CALLS_PROOF_OUT", "target/calls-proof"))
START_CHAT = "chat-calls-start"
CALL_CHAT = "chat-calls-events"


def fixture(root):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [
        fx.chat(START_CHAT, "Start Chat", last="s1"),
        fx.chat(CALL_CHAT, "Call Chat", last="c3"),
    ]
    messages = {
        START_CHAT: [fx.message(START_CHAT, "s1", fx.SAM, "Sam Sample", "<p>Hello</p>")],
        CALL_CHAT: [
            fx.message(CALL_CHAT, "c1", fx.SAM, "Sam Sample", "<callEventType>started</callEventType>", arrival="2026-12-13T09:00:00Z"),
            fx.message(CALL_CHAT, "c2", fx.SAM, "Sam Sample", "<callEventType>missed</callEventType>", arrival="2026-12-13T09:05:00Z"),
            fx.message(CALL_CHAT, "c3", fx.SAM, "Sam Sample", "<callEventType>ended</callEventType><duration>90</duration>", arrival="2026-12-13T09:06:00Z"),
        ],
    }
    fx.seed(syn, cache, chats, messages)
    return syn, cache, outbound


def external_of(root, name):
    path = root / f"{name}.external.jsonl"
    if not path.exists():
        return []
    return [{"kind": row.get("kind"), "url": row.get("url")} for row in map(json.loads, [line for line in path.read_text().splitlines() if line.strip()])]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        ext = root / "dial.external.jsonl"
        tree = fx.run_case(
            "01-dialpad-confirm",
            [
                {"t": 0.5, "type": "tap", "key": "teams-calls", "wait_s": 10},
                {"t": 1.2, "type": "click", "key": "teams-dial-number", "wait_s": 10},
                {"t": 1.5, "type": "type", "text": "+1 (415) 555-0100", "every": 0.01},
                {"t": 2.8, "type": "tap", "key": "teams-dial-review", "wait_s": 10},
                {"t": 3.5, "type": "tap", "key": "teams-dial-call", "wait_s": 10},
                {"t": 4.3, "type": "mark", "name": "called"},
            ],
            syn, cache, outbound, OUT,
            extra_env={"HARNESS_OPEN_EXTERNAL_LOG": str(ext)},
        )
        assert external_of(root, "dial") == [{"kind": "openExternal", "url": "tel:+14155550100"}], external_of(root, "dial")
        print("PASS dial pad validates, reviews and only then hands off tel:+14155550100", flush=True)

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        ext = root / "sms.external.jsonl"
        fx.run_case(
            "01b-sms-handoff",
            [
                {"t": 0.5, "type": "tap", "key": "teams-calls", "wait_s": 10},
                {"t": 1.2, "type": "click", "key": "teams-dial-number", "wait_s": 10},
                {"t": 1.5, "type": "type", "text": "+44 20 7946 0958", "every": 0.01},
                {"t": 2.8, "type": "tap", "key": "teams-dial-review", "wait_s": 10},
                {"t": 3.5, "type": "tap", "key": "teams-dial-sms", "wait_s": 10},
                {"t": 4.2, "type": "mark", "name": "texted"},
            ],
            syn, cache, outbound, OUT,
            extra_env={"HARNESS_OPEN_EXTERNAL_LOG": str(ext)},
        )
        assert external_of(root, "sms") == [{"kind": "openExternal", "url": "sms:+442079460958"}], external_of(root, "sms")
        print("PASS the reviewed phone number also hands off to the system SMS handler", flush=True)

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        ext = root / "cancel.external.jsonl"
        tree = fx.run_case(
            "02-dialpad-cancel",
            [
                {"t": 0.5, "type": "tap", "key": "teams-calls", "wait_s": 10},
                {"t": 1.0, "type": "click", "key": "teams-dial-number", "wait_s": 10},
                {"t": 1.5, "type": "type", "text": "+49 30 123456", "every": 0.01},
                {"t": 2.2, "type": "tap", "key": "teams-dial-review", "wait_s": 10},
                {"t": 2.8, "type": "mark", "name": "reviewed"},
                {"t": 3.1, "type": "tap", "key": "teams-dial-cancel", "wait_s": 10},
                {"t": 3.8, "type": "mark", "name": "cancelled"},
            ],
            syn, cache, outbound, OUT,
            extra_env={"HARNESS_OPEN_EXTERNAL_LOG": str(ext)},
        )
        keys = fx.keys_of(tree)
        assert "teams-dial-target" not in keys and external_of(root, "cancel") == [], external_of(root, "cancel")
        print("PASS cancelling the dial review dispatches nothing", flush=True)

    for name, bad, error in (
        ("03-invalid-letters", "12ab", "Enter a valid phone number."),
        ("04-invalid-short", "+123", "Enter a phone number with 7 to 15 digits."),
        ("05-invalid-country", "4155550100", "Start the number with + and the country code."),
    ):
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            syn, cache, outbound = fixture(root)
            ext = root / "bad.external.jsonl"
            tree = fx.run_case(
                name,
                [
                    {"t": 0.5, "type": "tap", "key": "teams-calls", "wait_s": 10},
                    {"t": 1.0, "type": "click", "key": "teams-dial-number", "wait_s": 10},
                    {"t": 1.5, "type": "type", "text": bad, "every": 0.01},
                    {"t": 2.2, "type": "tap", "key": "teams-dial-review", "wait_s": 10},
                    {"t": 2.9, "type": "mark", "name": name},
                ],
                syn, cache, outbound, OUT,
                extra_env={"HARNESS_OPEN_EXTERNAL_LOG": str(ext)},
            )
            by_key = {e.get("key"): e.get("text") for e in tree["elements"] if e.get("key")}
            assert by_key.get("teams-dial-error") == error, by_key
            assert "teams-dial-target" not in fx.keys_of(tree) and external_of(root, "bad") == []
    print("PASS invalid dial pad numbers stay on the dial pad with clear errors", flush=True)

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        started = fx.mid(CALL_CHAT, "c1")
        missed = fx.mid(CALL_CHAT, "c2")
        ended = fx.mid(CALL_CHAT, "c3")
        tree = fx.run_case(
            "06-call-missed-filter",
            [
                {"t": 0.5, "type": "tap", "key": "teams-calls", "wait_s": 10},
                {"t": 1.5, "type": "tap", "key": "teams-calls-missed", "wait_s": 10},
                {"t": 2.2, "type": "mark", "name": "missed"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert f"teams-call-{missed}" in keys and f"teams-call-{started}" not in keys and f"teams-call-{ended}" not in keys, sorted(k for k in keys if "call" in k)
        assert "Missed call" in text and "Show all calls" in text, text[:400]
        print("PASS the missed filter keeps only missed call events", flush=True)

        tree = fx.run_case(
            "07-call-jump",
            [
                {"t": 0.5, "type": "tap", "key": "teams-calls", "wait_s": 10},
                {"t": 1.5, "type": "tap", "key": f"teams-call-{missed}", "wait_s": 10},
                {"t": 3.0, "type": "mark", "name": "jumped"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-calls-dialog" not in keys
        assert f"teams-search-highlight-{missed}" in keys, sorted(k for k in keys if "highlight" in k)
        assert "Call Chat" in text and "Missed call" in text, text[:500]
        print("PASS choosing a call opens its chat at that call message", flush=True)

        tree = fx.run_case(
            "08-call-history-all",
            [
                {"t": 0.5, "type": "tap", "key": "teams-calls", "wait_s": 10},
                {"t": 1.4, "type": "mark", "name": "all"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert all(f"teams-call-{mid}" in keys for mid in (started, missed, ended)), sorted(k for k in keys if "call" in k)
        assert "Call started" in text and "Missed call" in text and "Call ended · 1m 30s" in text, text[:500]
        print("PASS the calls view lists started, missed and ended events from cached messages", flush=True)

    print("ALL CALLS E2E CHECKS PASSED (7/7)")


if __name__ == "__main__":
    main()
