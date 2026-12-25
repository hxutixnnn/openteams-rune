#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile
import time

import teams_batch2_fixtures as fx
from teams_pin_fixtures import alerts, push

OUT = pathlib.Path(os.environ.get("BLOCK_CONTACTS_PROOF_OUT", "target/block-contacts-proof"))
CHAT = "chat-block-1"
TARGET = "chat-block-target"
OID = "00000000-0000-0000-0000-0000000000c1"
SECRET = "Blocked preview"


def fixture(root):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [
        fx.chat(CHAT, "Block Contacts", ts="2026-12-13T09:10:00Z", last="m1"),
        fx.chat(TARGET, "Blocked Sender", ts="2026-12-13T09:05:00Z", last="m2"),
    ]
    messages = {
        CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Hello there</p>")],
        TARGET: [fx.message(TARGET, "m2", fx.SAM, "Sam Sample", "<p>Older note</p>")],
    }
    fx.seed(syn, cache, chats, messages)
    alerts(syn, [])
    outbound.write_text("")
    return syn, cache, outbound


def open_profile():
    return [
        {"t": 1.0, "type": "click", "key": "teams-person-avatar-Sam Sample", "wait_s": 10},
        {"t": 2.0, "type": "mark", "name": "profile"},
    ]


def words(tree):
    values = set()
    for element in tree.get("elements", []):
        for field in ("text", "label"):
            value = element.get(field)
            if isinstance(value, str) and value:
                values.add(value)
    return values


def payload():
    return {
        "resourceType": "NewMessage",
        "resource": {
            "conversationLink": "https://notifications.skype.net/v1/users/ME/conversations/{chat}",
            "id": "m-notify",
            "messagetype": "RichText/Html",
            "content": f"<p>{SECRET}</p>",
            "imdisplayname": "Sam Sample",
            "from": f"https://notifications.skype.net/v1/users/ME/contacts/{fx.SAM}",
        },
    }


def publish(syn):
    chats_path = syn / "chats.json"
    messages_path = syn / "messages" / f"{TARGET}.json"
    chats = json.loads(chats_path.read_text())
    chat = next(row for row in chats if row["id"] == TARGET)
    messages = json.loads(messages_path.read_text())
    messages.append(dict(messages[0], id="m-notify", html=f"<p>{SECRET}</p>", arrival="2026-12-13T09:06:00Z"))
    chat.update(last_id="m-notify", preview=SECRET, ts="2026-12-13T09:06:00Z", unread=True, unread_count=1)
    chats_path.write_text(json.dumps(chats))
    messages_path.write_text(json.dumps(messages))


def notifications(outbound):
    return [row for row in fx.records(outbound) if row.get("type") == "notification"]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        tree = fx.run_case("01-block-contact", open_profile() + [
            {"t": 2.3, "type": "click", "key": "teams-profile-block", "wait_s": 10},
            {"t": 3.1, "type": "mark", "name": "blocked"},
        ], syn, cache, outbound, OUT)
        text = words(tree)
        assert "Unblock contact" in text and "Block contact" not in text, sorted(text)
        blocked = json.loads((cache / "teams_blocked_contacts.json").read_text())["payload"]
        assert blocked == {OID: "Sam Sample"}, blocked
        print("PASS blocking a contact from the profile card persists the local block list")

        tree = fx.run_case("02-persisted", open_profile(), syn, cache, outbound, OUT)
        assert "Unblock contact" in words(tree), sorted(words(tree))
        tree = fx.run_case("03-manage-blocked", [
            {"t": 0.9, "type": "tap", "key": "teams-contacts", "wait_s": 10},
            {"t": 2.1, "type": "mark", "name": "contacts"},
        ], syn, cache, outbound, OUT)
        keys, text = fx.keys_of(tree), words(tree)
        assert "teams-contacts-blocked" in keys and f"teams-blocked-{OID}" in keys, sorted(keys)
        assert "Blocked contacts" in text and "Sam Sample" in text, sorted(text)
        tree = fx.run_case("04-unblock", [
            {"t": 0.9, "type": "tap", "key": "teams-contacts", "wait_s": 10},
            {"t": 2.0, "type": "tap", "key": f"teams-unblock-{OID}", "wait_s": 10},
            {"t": 2.8, "type": "mark", "name": "unblocked"},
        ], syn, cache, outbound, OUT)
        blocked = json.loads((cache / "teams_blocked_contacts.json").read_text())["payload"]
        assert blocked == {} and "teams-contacts-blocked" not in fx.keys_of(tree), blocked
        print("PASS the Contacts dialog lists blocked contacts and unblocks them")

        blocked_payload = json.loads(json.dumps(payload()).replace("{chat}", TARGET))
        (cache / "teams_blocked_contacts.json").write_text(json.dumps({"version": 1, "accountID": "synthetic-account", "tenantID": "synthetic-tenant", "payload": {OID: "Sam Sample"}}))
        publish(syn)
        blocked_tree = fx.run_case("05-notify-blocked", [
            {"t": 3.8, "type": "mark", "name": "blocked-notify"},
        ], syn, cache, outbound, OUT, push_payload=blocked_payload, push_prepare=lambda: time.sleep(0.2))
        assert notifications(outbound) == [], notifications(outbound)
        (cache / "teams_blocked_contacts.json").write_text(json.dumps({"version": 1, "accountID": "synthetic-account", "tenantID": "synthetic-tenant", "payload": {}}))
        publish(syn)
        open_tree = fx.run_case("06-notify-open", [
            {"t": 3.8, "type": "mark", "name": "open-notify"},
        ], syn, cache, outbound, OUT, push_payload=blocked_payload, push_prepare=lambda: time.sleep(0.2))
        notes = notifications(outbound)
        assert len(notes) == 1 and notes[0]["chat"] == TARGET and notes[0]["messageId"] == "m-notify", notes
        assert SECRET in notes[0]["body"], notes[0]
        print("PASS notifications from a blocked contact are suppressed and resume after unblocking")

    print("ALL BLOCK CONTACTS E2E CHECKS PASSED (6/6)")


if __name__ == "__main__":
    main()
