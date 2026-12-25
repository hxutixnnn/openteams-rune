#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx
from teams_pin_fixtures import alerts, favorites

OUT = pathlib.Path(os.environ.get("PRIORITY_PROOF_OUT", "target/priority-proof"))
OPEN_CHAT = "chat-priority-open"
BETA = "chat-priority-beta"
SAM_OID = fx.SAM.removeprefix("8:orgid:")


def fixture(root, muted=False):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [
        fx.chat(OPEN_CHAT, "Open Chat", last="o1"),
        fx.chat(BETA, "Beta Design", unread=1, muted=muted, last="b1"),
    ]
    messages = {
        OPEN_CHAT: [fx.message(OPEN_CHAT, "o1", fx.SAM, "Sam Sample", "<p>Open note</p>")],
        BETA: [fx.message(BETA, "b1", fx.SAM, "Sam Sample", "<p>Beta note</p>")],
    }
    fx.seed(syn, cache, chats, messages)
    favorites(syn, [])
    alerts(syn, [BETA] if muted else [])
    (syn / "presence-routes.json").write_text(json.dumps({"regionGtms": {
        "unifiedPresence": "https://emea.presence.teams.microsoft.com/",
        "presenceUPS": "https://teams.cloud.microsoft/api/ups/emea/",
    }}))
    (syn / "presence.json").write_text(json.dumps({"status": 200, "body": [
        {"mri": "8:orgid:synthetic-account", "status": 20000, "presence": {"availability": "DoNotDisturb"}},
        {"mri": fx.SAM, "status": 20000, "presence": {"availability": "Available"}},
    ]}))
    return syn, cache, outbound


def seed_priority(cache):
    envelope = {"version": 1, "accountID": "synthetic-account", "tenantID": "synthetic-tenant",
                "payload": {SAM_OID: "Sam Sample"}}
    (cache / "teams_priority_contacts.json").write_text(json.dumps(envelope))


def payload(kind="message"):
    resource = {
        "conversationLink": f"https://notifications.skype.net/v1/users/ME/conversations/{BETA}",
        "id": "m-priority", "messagetype": "RichText/Html", "imdisplayname": "Sam Sample",
        "from": f"https://notifications.skype.net/v1/users/ME/contacts/{fx.SAM}",
        "content": "<p>Priority note</p>", "properties": {},
    }
    if kind == "mention":
        resource["content"] = '<p><at id="0">Synthetic User</at> priority mention</p>'
        resource["properties"] = {"mentions": json.dumps([{"mri": "8:orgid:synthetic-account", "name": "Synthetic User"}])}
    return {"resourceType": "NewMessage", "resource": resource}


def notes(outbound):
    return [row for row in fx.records(outbound) if row.get("type") == "notification"]


def open_settings():
    return [
        {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
        {"t": 0.9, "type": "type", "text": "/settings"},
        {"t": 1.5, "type": "key", "name": "Enter"},
    ]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        outbound.write_text("")
        fx.run_case(
            "01-dnd-nonpriority-suppressed",
            [{"t": 4.2, "type": "mark", "name": "waited"}],
            syn, cache, outbound, OUT,
            push_payload=payload(), delay=1.5,
        )
        assert notes(outbound) == [], notes(outbound)
        print("PASS a non-priority message stays quiet while own status is Do not disturb", flush=True)

        tree = fx.run_case(
            "02-make-priority",
            [
                {"t": 0.5, "type": "click", "key": "teams-avatar", "wait_s": 10},
                {"t": 1.3, "type": "tap", "key": "teams-profile-priority", "wait_s": 10},
                {"t": 2.1, "type": "mark", "name": "priority"},
            ],
            syn, cache, outbound, OUT,
        )
        saved = json.loads((cache / "teams_priority_contacts.json").read_text())["payload"]
        assert saved == {SAM_OID: "Sam Sample"}, saved
        labels = [e.get("label") for e in tree["elements"] if e.get("key") == "teams-profile-priority"]
        assert "Remove priority contact" in labels, labels
        outbound.write_text("")
        fx.run_case(
            "03-priority-breaks-dnd-after-restart",
            [{"t": 4.2, "type": "mark", "name": "waited"}],
            syn, cache, outbound, OUT,
            push_payload=payload(), delay=1.5,
        )
        delivered = notes(outbound)
        assert len(delivered) == 1 and delivered[0]["chat"] == BETA, delivered
        assert "Priority note" in delivered[0]["body"], delivered
        print("PASS a persisted priority contact still notifies through Do not disturb after restart", flush=True)

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root, muted=True)
        seed_priority(cache)
        outbound.write_text("")
        fx.run_case(
            "04-muted-priority-suppressed",
            [{"t": 4.2, "type": "mark", "name": "waited"}],
            syn, cache, outbound, OUT,
            push_payload=payload(), delay=1.5,
        )
        assert notes(outbound) == [], notes(outbound)
        print("PASS muting a chat still suppresses priority notifications", flush=True)

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        seed_priority(cache)
        outbound.write_text("")
        fx.run_case(
            "05-master-off-suppressed",
            open_settings() + [
                {"t": 2.2, "type": "tap", "key": "teams-notify-switch", "wait_s": 10},
                {"t": 2.8, "type": "tap", "key": "settings-back", "wait_s": 10},
                {"t": 7.2, "type": "mark", "name": "waited"},
            ],
            syn, cache, outbound, OUT,
            push_payload=payload(), delay=3.8,
        )
        assert notes(outbound) == [], notes(outbound)
        print("PASS master Teams notifications off still suppresses priority notifications", flush=True)

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        seed_priority(cache)
        outbound.write_text("")
        fx.run_case(
            "06-type-off-suppressed",
            open_settings() + [
                {"t": 2.2, "type": "tap", "key": "teams-notify-mentions-switch", "wait_s": 10},
                {"t": 2.8, "type": "tap", "key": "settings-back", "wait_s": 10},
                {"t": 7.2, "type": "mark", "name": "waited"},
            ],
            syn, cache, outbound, OUT,
            push_payload=payload("mention"), delay=3.8,
        )
        assert notes(outbound) == [], notes(outbound)
        print("PASS Mentions & replies off still suppresses a priority mention", flush=True)

    print("ALL PRIORITY CONTACTS E2E CHECKS PASSED (6/6)")


if __name__ == "__main__":
    main()
