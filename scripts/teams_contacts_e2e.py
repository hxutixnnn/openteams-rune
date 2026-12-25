#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("CONTACTS_PROOF_OUT", "target/contacts-proof"))
CHAT = "chat-contacts-1"
BASE = "https://graph.microsoft.com/v1.0/me/contacts?$top=100&$select=id,displayName,emailAddresses,mobilePhone,businessPhones,jobTitle"
NEXT = "https://graph.microsoft.com/v1.0/me/contacts?$top=100&$select=id,displayName,emailAddresses,mobilePhone,businessPhones,jobTitle&$skiptoken=page2"


def fixture(root):
    syn, cache = root / "syn", root / "cache"
    chats = [fx.chat(CHAT, "Contacts Proof")]
    messages = {CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Hello</p>")]}
    fx.seed(syn, cache, chats, messages)
    (syn / "contacts-0.json").write_text(json.dumps({
        "value": [{
            "id": "contact-1",
            "displayName": "Ada Example",
            "emailAddresses": [{"address": "ada@example.test"}],
            "jobTitle": "Design Lead",
            "businessPhones": ["+1 555 0100"],
        }],
        "@odata.nextLink": NEXT,
    }))
    (syn / "contacts-1.json").write_text(json.dumps({
        "value": [{
            "id": "contact-2",
            "displayName": "Sam Sample",
            "emailAddresses": [{"address": "sam@example.test"}],
            "mobilePhone": "+1 555 0101",
        }, {
            "id": "contact-3",
            "displayName": "Renée <QA> & 😀",
            "emailAddresses": [{"address": "renee+qa@example.test"}],
            "jobTitle": "Lead | Ops",
            "businessPhones": ["+1 555 0102", "+1 555 0103"],
        }],
    }))
    return syn, cache, root / "outbound.jsonl"


def contacts_calls(outbound):
    return [row for row in fx.records(outbound) if row.get("type") == "contacts"]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        tree = fx.run_case(
            "01-contacts-list",
            [
                {"t": 1.0, "type": "tap", "key": "teams-contacts", "wait_s": 10},
                {"t": 2.4, "type": "mark", "name": "loaded"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-contacts-dialog" in keys, keys
        assert "teams-contact-contact-1" in keys and "teams-contact-contact-2" in keys, keys
        assert "Ada Example" in text and "ada@example.test" in text, text
        assert "Sam Sample" in text and "sam@example.test" in text, text
        calls = contacts_calls(outbound)
        assert len(calls) == 2, calls
        assert calls[0] == {"type": "contacts", "method": "GET", "url": BASE, "authorization": "Bearer synthetic-graph"}, calls
        assert calls[1] == {"type": "contacts", "method": "GET", "url": NEXT, "authorization": "Bearer synthetic-graph"}, calls
        print("PASS Contacts reads both paged Graph responses with the existing Graph token")

        outbound.write_text("")
        tree = fx.run_case(
            "02-contacts-refresh",
            [
                {"t": 1.0, "type": "tap", "key": "teams-contacts", "wait_s": 10},
                {"t": 2.2, "type": "tap", "key": "teams-contacts-refresh", "wait_s": 10},
                {"t": 3.4, "type": "mark", "name": "refreshed"},
            ],
            syn, cache, outbound, OUT,
        )
        calls = contacts_calls(outbound)
        assert len(calls) == 4, calls
        assert [call["url"] for call in calls] == [BASE, NEXT, BASE, NEXT], calls
        assert "teams-contact-contact-1" in fx.keys_of(tree), fx.keys_of(tree)
        print("PASS Refresh repeats the paged Graph contacts sync")

        outbound.write_text("")
        expected = "Hello Contact: Renée <QA> & 😀\nTitle: Lead | Ops"
        tree = fx.run_case(
            "03-share-contact",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.8, "type": "type", "text": "Hello ", "every": 0.01},
                {"t": 1.4, "type": "tap", "key": "teams-contacts", "wait_s": 10},
                {"t": 2.2, "type": "tap", "key": "teams-contact-share-contact-3", "wait_s": 10},
                {"t": 2.8, "type": "mark", "name": "preview"},
                {"t": 3.1, "type": "tap", "key": "teams-share-email", "wait_s": 10},
                {"t": 3.6, "type": "tap", "key": "teams-share-phone", "wait_s": 10},
                {"t": 4.2, "type": "mark", "name": "toggled"},
                {"t": 4.6, "type": "tap", "key": "teams-contact-share-insert", "wait_s": 10},
                {"t": 5.3, "type": "tap", "key": "submit", "wait_s": 10},
                {"t": 6.3, "type": "mark", "name": "sent"},
            ],
            syn, cache, outbound, OUT,
        )
        sent = [row for row in fx.records(outbound) if row.get("chat") == CHAT and "clientmessageid" in row]
        assert len(sent) == 1 and sent[0]["text"] == expected, (sent, expected)
        assert "teams-contacts-dialog" not in fx.keys_of(tree)
        print("PASS share contact previews selected fields, preserves the draft and sends escaped plain text")

    print("ALL CONTACTS E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
