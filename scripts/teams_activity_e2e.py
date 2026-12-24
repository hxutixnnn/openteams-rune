#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("ACTIVITY_PROOF_OUT", "target/activity-proof"))
CHAT = "chat-activity-1"


def fixture(root, blank=False):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(CHAT, "Activity Proof", last="m3")]
    if blank:
        messages = {CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Plain message</p>")]}
    else:
        messages = {CHAT: [
            fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Mentioned you in the plan</p>", mentions_me=True, arrival="2026-12-13T09:01:00Z"),
            fx.message(CHAT, "m2", fx.SAM, "Sam Sample", "<p>Replying to your note</p>", reply_to={"message_id": "m0", "sender_id": fx.ACCOUNT, "time_ms": 1}, arrival="2026-12-13T09:02:00Z"),
            fx.message(CHAT, "m3", fx.SAM, "Sam Sample", "<p>Reacted to your update</p>", reactions=[{"key": "like", "count": 1}], arrival="2026-12-13T09:03:00Z"),
        ]}
    fx.seed(syn, cache, chats, messages)
    return syn, cache, outbound, messages


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound, messages = fixture(pathlib.Path(td))
        tree = fx.run_case(
            "01-activity-feed",
            [
                {"t": 1.0, "type": "tap", "key": "teams-activityfeed", "wait_s": 10},
                {"t": 2.0, "type": "mark", "name": "feed"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-activity-dialog" in keys, keys
        for message_id in ("m1", "m2", "m3"):
            assert f"teams-activity-item-{fx.mid(CHAT, message_id)}" in keys, keys
        assert "Mentioned you" in text and "Replied" in text and "Reacted" in text, text
        print("PASS Activity derives mention, reply and reaction items")

        target = fx.mid(CHAT, "m2")
        tree = fx.run_case(
            "02-activity-jump",
            [
                {"t": 1.0, "type": "tap", "key": "teams-activityfeed", "wait_s": 10},
                {"t": 1.8, "type": "tap", "key": f"teams-activity-item-{target}", "wait_s": 10},
                {"t": 2.8, "type": "mark", "name": "jumped"},
            ],
            syn, cache, outbound, OUT,
        )
        keys = fx.keys_of(tree)
        assert "teams-activity-dialog" not in keys, keys
        assert f"teams-search-highlight-{target}" in keys, sorted(k for k in keys if "highlight" in k)
        print("PASS Activity jump opens the chat and highlights the message")

        tree = fx.run_case(
            "03-activity-live",
            [
                {"t": 1.0, "type": "tap", "key": "teams-activityfeed", "wait_s": 10},
                {"t": 4.6, "type": "mark", "name": "live"},
            ],
            syn, cache, outbound, OUT,
            push_payload={
                "resourceType": "NewMessage",
                "resource": {
                    "conversationLink": f"https://notifications.skype.net/v1/users/ME/conversations/{CHAT}",
                    "id": "m-live",
                    "messagetype": "RichText/Html",
                    "content": '<p><at id="0">Synthetic User</at> live mention</p>',
                    "imdisplayname": "Sam Sample",
                    "from": "https://notifications.skype.net/v1/users/ME/contacts/8:orgid:sam-1",
                    "properties": {"mentions": json.dumps([{"mri": "8:orgid:synthetic-account", "name": "Synthetic User"}])},
                },
            },
            push_prepare=lambda: (syn / "messages" / f"{CHAT}.json").write_text(json.dumps(messages[CHAT] + [
                fx.message(CHAT, "m-live", fx.SAM, "Sam Sample", "<p>Live mention</p>", mentions_me=True, arrival="2026-12-13T09:04:00Z"),
            ])),
            delay=0.4,
        )
        keys = fx.keys_of(tree)
        assert f"teams-activity-item-{fx.mid(CHAT, 'm-live')}" in keys, sorted(k for k in keys if "activity" in k)
        print("PASS Activity refreshes live from a realtime mention")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound, _ = fixture(pathlib.Path(td), blank=True)
        tree = fx.run_case(
            "04-activity-empty",
            [
                {"t": 1.0, "type": "tap", "key": "teams-activityfeed", "wait_s": 10},
                {"t": 2.0, "type": "mark", "name": "empty"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-activity-empty" in keys, keys
        assert "No mentions, replies or reactions yet" in text, text
        print("PASS Activity shows its empty state")

    print("ALL ACTIVITY E2E CHECKS PASSED (4/4)")


if __name__ == "__main__":
    main()
