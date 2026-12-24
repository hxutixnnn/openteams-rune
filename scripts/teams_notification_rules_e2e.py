#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx
from teams_mark_all_read_e2e import BETA, seed


OUT = pathlib.Path(os.environ.get("NOTIFICATION_RULES_PROOF_OUT", "target/notification-rules-proof"))
LINK = f"https://notifications.skype.net/v1/users/ME/conversations/{BETA}"


def payload(kind):
    resource = {
        "conversationLink": LINK,
        "id": f"m-{kind}",
        "messagetype": "RichText/Html",
        "imdisplayname": "Sam Sample",
        "from": "https://notifications.skype.net/v1/users/ME/contacts/8:orgid:sam-1",
        "properties": {},
    }
    if kind == "mention":
        resource["content"] = '<p><at id="0">Synthetic User</at> please review</p>'
        resource["properties"] = {"mentions": json.dumps([{"mri": "8:orgid:synthetic-account", "name": "Synthetic User"}])}
        return {"resourceType": "NewMessage", "resource": resource}
    if kind == "reply":
        resource["content"] = "<p>Replying to your note</p>"
        resource["properties"] = {"qtdMsgs": json.dumps([{"messageId": "m1", "sender": "8:orgid:sam-1", "time": 1}])}
        return {"resourceType": "NewMessage", "resource": resource}
    if kind == "reaction":
        resource["content"] = ""
        resource["properties"] = {"emotions": json.dumps([{"key": "like", "users": ["8:orgid:sam-1"]}])}
        return {"resourceType": "PartialMessageUpdate", "resource": resource}
    resource["content"] = "<p>Plain update</p>"
    return {"resourceType": "NewMessage", "resource": resource}


def open_settings():
    return [
        {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
        {"t": 0.9, "type": "type", "text": "/settings"},
        {"t": 1.5, "type": "key", "name": "Enter"},
    ]


def toggle(key, scroll=0):
    actions = open_settings()
    if scroll:
        actions.append({"t": 2.1, "type": "wheel", "x": 900, "y": 600, "dy": scroll})
    return actions + [
        {"t": 2.4, "type": "tap", "key": key, "wait_s": 10},
        {"t": 3.0, "type": "tap", "key": "settings-back", "wait_s": 10},
        {"t": 6.0, "type": "mark", "name": "toggled"},
    ]


def run(name, actions, kind, delay=0.4):
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
        cache.mkdir(parents=True)
        seed(syn, cache)
        tree = fx.run_case(
            name, actions, syn, cache, outbound, OUT,
            push_payload=payload(kind), delay=delay,
        )
        notes = [row for row in fx.records(outbound) if row.get("type") == "notification"]
        return tree, notes


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
        cache.mkdir(parents=True)
        seed(syn, cache)
        outbound.write_text("")
        tree = fx.run_case(
            "00-settings-rows",
            open_settings() + [{"t": 2.6, "type": "mark", "name": "settings"}],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        for key in ("setting-settings-teams-notify-mentions", "teams-notify-mentions-switch",
                    "setting-settings-teams-notify-reactions", "teams-notify-reactions-switch",
                    "setting-settings-teams-notify-channels", "teams-notify-channels-switch"):
            assert key in keys, (key, sorted(k for k in keys if "notify" in k))
        assert "Mentions & replies" in text and "Reactions" in text and "Followed channels" in text, text
        print("PASS Settings shows Mentions & replies, Reactions and Followed channels rules")

    tree, notes = run("01-mention-default", [{"t": 3.6, "type": "mark", "name": "mention"}], "mention")
    assert len(notes) == 1 and notes[0]["chat"] == BETA, notes
    assert "please review" in notes[0]["body"], notes[0]
    print("PASS a mention notifies by default")

    tree, notes = run(
        "02-mention-off",
        toggle("teams-notify-mentions-switch"),
        "mention",
        delay=3.6,
    )
    assert notes == [], notes
    print("PASS Mentions & replies off suppresses a mention banner")

    tree, notes = run(
        "03-reply-off",
        toggle("teams-notify-mentions-switch"),
        "reply",
        delay=3.6,
    )
    assert notes == [], notes
    print("PASS Mentions & replies off suppresses a reply banner")

    tree, notes = run(
        "04-plain-still-notifies",
        toggle("teams-notify-mentions-switch"),
        "message",
        delay=3.6,
    )
    assert len(notes) == 1 and notes[0]["chat"] == BETA, notes
    print("PASS Mentions & replies off still allows an ordinary message banner")

    tree, notes = run("05-reaction-default", [{"t": 3.6, "type": "mark", "name": "reaction"}], "reaction")
    assert len(notes) == 1 and notes[0]["chat"] == BETA, notes
    assert "Reacted to a message" in notes[0]["body"], notes[0]
    print("PASS a reaction notifies by default")

    tree, notes = run(
        "06-reaction-off",
        toggle("teams-notify-reactions-switch", scroll=-340),
        "reaction",
        delay=4.0,
    )
    assert notes == [], notes
    print("PASS Reactions off suppresses a reaction banner")

    print("ALL NOTIFICATION RULES E2E CHECKS PASSED (7/7)")


if __name__ == "__main__":
    main()
