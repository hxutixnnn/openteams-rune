import datetime as dt
import hashlib
import json
import os
import pathlib
import re
import sys
import tempfile
import threading
from urllib.parse import quote
from zoneinfo import ZoneInfo

sys.dont_write_bytecode = True
os.environ["TZ"] = "UTC"
import teams_saved_e2e as base
from teams_formatting_e2e import Steps

OUT = pathlib.Path(os.environ.get("REMINDERS_PROOF_OUT", "target/reminders-proof"))
START = 1797412800000
LATER = 1797417000000
TOMORROW = 1797498000000
NEXT_WEEK = 1797843600000
CUSTOM = int(dt.datetime(2026, 12, 24, 18, 45, tzinfo=dt.timezone.utc).timestamp() * 1000)
MENU = "teams-menu-" + base.key(base.CHAT)
MARK = "teams-reminder-" + base.key(base.CHAT)
OTHER_CHAT = "19:ada_me@unq.gbl.spaces"


def mid_key(chat, message_id):
    return "msg_teams" + hashlib.sha256(f"{chat}\n{message_id}".encode()).hexdigest()[:24]


def reminder_id(chat, message_id):
    digest = hashlib.sha256(f"{chat}\n{message_id}".encode()).hexdigest()[:24]
    return f"teams-reminder-synthetic-account-{digest}"


def scheduled(chat, message_id, due, body=base.TEXT, sound=True):
    return {"type": "reminder_schedule", "identifier": reminder_id(chat, message_id),
            "chat": chat, "messageId": message_id, "due": due,
            "title": "Teams · Reminder", "body": body, "sound": sound}


def cancelled(chat, message_id):
    return {"type": "reminder_cancel", "identifier": reminder_id(chat, message_id),
            "chat": chat, "messageId": message_id}


def kinds(records):
    return [record.get("type") for record in records]


def prepare(root, reply, status, existing, own=False, due=NEXT_WEEK, start=START, chat=None, message_id=None, reply_root=None, preview=None):
    syn, cache = root / "syn", root / "cache"
    base.prepare(syn, cache, "reply" if reply else "menu")
    (syn / "reminder-write.json").write_text(json.dumps({"status": status}))
    (syn / "reminder-clock.json").write_text(str(start))
    if own:
        for path in (syn / "messages" / f"{base.CHAT}.json", cache / f"chat-{base.digest(base.CHAT)}.json"):
            data = json.loads(path.read_text())
            messages = data["payload"] if isinstance(data, dict) else data
            messages[0].update(sender_name="Synthetic User", sender_id="8:orgid:synthetic-account")
            path.write_text(json.dumps(data))
    if existing:
        reminder = {"chat": chat or base.CHAT, "id": message_id or base.ID,
                    "root": reply_root or (base.ROOT if reply else base.ID),
                    "due": due, "preview": preview or base.TEXT, "fired": False}
        envelope = {"version": 1, "accountID": "synthetic-account", "tenantID": "synthetic-tenant",
                    "payload": [reminder]}
        (cache / "reminders.json").write_text(json.dumps(envelope))
    return syn, cache


def run(name, choice=None, reply=False, status=200, existing=False, custom=None, open_menu=True,
        own=False, due=NEXT_WEEK, start=START, delete=False, tz="UTC", advance=False, privacy=False,
        chat=None, message_id=None, reply_root=None):
    with tempfile.TemporaryDirectory() as td:
        root_dir = pathlib.Path(td)
        syn, cache = prepare(root_dir, reply, status, existing, own, due, start, chat, message_id, reply_root)
        steps = Steps()
        if privacy:
            steps.click()
            steps.type("/settings")
            steps.key("Enter")
            steps.tap("teams-notify-preview-switch", 0.7)
            steps.tap("settings-back", 0.8)
        if open_menu:
            steps.tap(MENU)
            steps.tap("popup-item-delete" if delete else "popup-item-reminder")
        if choice and not delete:
            steps.tap("popup-item-reminder-" + choice, 0.75)
        if custom is not None:
            steps.click("reminder-time")
            steps.key("a")
            steps.type(custom)
            steps.tap("reminder-confirm", 0.85)
        steps.t += 6.0 if advance else 1.35
        steps.add("mark", name=name)
        outbound = root_dir / "outbound.jsonl"
        os.environ["TZ"] = tz
        timer = None
        if advance:
            def advance_clock():
                (syn / "reminder-clock.json").write_text(str(start + 3000))
            timer = threading.Timer(6.0, advance_clock)
            timer.start()
        tree = base.harness.run_case(name, steps.actions, syn, cache, outbound)
        if timer is not None:
            timer.join()
        records = [json.loads(line) for line in outbound.read_text().splitlines() if line.strip()]
        records = [record for record in records if record.get("type", "").startswith("reminder_")]
        stored = None
        if (cache / "reminders.json").exists():
            stored = json.loads((cache / "reminders.json").read_text())["payload"]
        return tree, records, stored


def one(records, kind):
    matching = [record for record in records if record.get("type") == kind]
    assert len(matching) == 1, (kind, matching)
    return matching[0]


def check_write(event, root, body):
    headers = dict(event["headers"])
    cv = headers.pop("ms-cv")
    assert re.fullmatch(r"[A-Za-z0-9+/]{22}\.0", cv), cv
    assert event == {"type": "reminder_write", "method": "PUT",
                     "url": base.BASE + quote(base.CHAT, safe="") + "/rcmetadata/" + root,
                     "headers": {**base.AUTH, "content-type": "application/json", "ms-cv": cv},
                     "body": body}, event
    assert headers == {**base.AUTH, "content-type": "application/json"}, headers


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    base.harness.OUT = OUT

    tree, records, _ = run("menu")
    text = base.all_text(tree)
    assert not records, records
    for label in ("Remind me", "Now", "Later today", "Tomorrow", "Next week", "Custom"):
        assert label in text, (label, text)
    print("PASS reminder menu shows every official preset", flush=True)

    for choice, expected in (("later_today", LATER), ("tomorrow", TOMORROW), ("next_week", NEXT_WEEK)):
        tree, records, stored = run(choice, choice)
        check_write(one(records, "reminder_write"), base.ID, {"r": expected, "mid": int(base.ID)})
        assert one(records, "reminder_schedule") == scheduled(base.CHAT, base.ID, expected), records
        assert MARK in base.keys_of(tree), base.keys_of(tree)
        assert "A reminder has been set." in base.all_text(tree)
        assert stored[0]["due"] == expected and stored[0]["fired"] is False, stored
        print(f"PASS {choice} writes the exact local preset timestamp and schedules its notification", flush=True)

    ny = ZoneInfo("America/New_York")
    ny_start = int(dt.datetime(2026, 12, 16, 9, 20, tzinfo=ny).timestamp() * 1000)
    ny_later = int(dt.datetime(2026, 12, 16, 10, 30, tzinfo=ny).timestamp() * 1000)
    tree, records, stored = run("non-utc", "later_today", start=ny_start, tz="America/New_York")
    check_write(one(records, "reminder_write"), base.ID, {"r": ny_later, "mid": int(base.ID)})
    assert one(records, "reminder_schedule") == scheduled(base.CHAT, base.ID, ny_later), records
    assert stored[0]["due"] == ny_later, stored
    print("PASS a non-UTC preset uses local Unix time rather than UTC arithmetic", flush=True)

    tree, records, stored = run("reply-root", "tomorrow", reply=True)
    check_write(one(records, "reminder_write"), base.ROOT, {"r": TOMORROW, "mid": int(base.ID)})
    assert one(records, "reminder_schedule") == scheduled(base.CHAT, base.ID, TOMORROW), records
    print("PASS a reply reminder writes to its reply-chain root", flush=True)

    tree, records, stored = run("custom", "custom", custom="2026-12-24 18:45")
    check_write(one(records, "reminder_write"), base.ID, {"r": CUSTOM, "mid": int(base.ID)})
    assert one(records, "reminder_schedule") == scheduled(base.CHAT, base.ID, CUSTOM), records
    assert stored[0]["due"] == CUSTOM, stored
    assert "reminder-card" not in base.keys_of(tree)
    print("PASS custom local date and time writes the confirmed timestamp", flush=True)

    tree, records, stored = run("custom-past", "custom", custom="2000-01-01 12:30")
    assert not records, records
    assert "reminder-card" in base.keys_of(tree)
    assert "future time" in base.all_text(tree)
    print("PASS a past custom time stays in the dialog without a write", flush=True)

    tree, records, _ = run("edit-menu", existing=True)
    assert kinds(records) == ["reminder_schedule"], records
    assert one(records, "reminder_schedule") == scheduled(base.CHAT, base.ID, NEXT_WEEK)
    assert "Edit reminder" in base.all_text(tree)
    assert "Remove reminder" in base.all_text(tree)
    print("PASS an existing reminder offers Edit reminder and Remove reminder", flush=True)

    tree, records, stored = run("edit", "later_today", existing=True)
    assert "A reminder has been set." in base.all_text(tree)
    check_write(one(records, "reminder_write"), base.ID, {"r": LATER, "mid": int(base.ID)})
    assert kinds(records) == ["reminder_schedule", "reminder_write", "reminder_cancel", "reminder_schedule"], records
    assert records[0] == scheduled(base.CHAT, base.ID, NEXT_WEEK), records
    assert records[2] == cancelled(base.CHAT, base.ID), records
    assert records[3] == scheduled(base.CHAT, base.ID, LATER), records
    assert stored[0]["due"] == LATER, stored
    print("PASS an existing reminder can be edited and replaces its scheduled notification", flush=True)

    tree, records, stored = run("remove", "remove", existing=True)
    check_write(one(records, "reminder_write"), base.ID, {"dr": True, "mid": int(base.ID)})
    assert kinds(records) == ["reminder_schedule", "reminder_write", "reminder_cancel"], records
    assert records[2] == cancelled(base.CHAT, base.ID), records
    assert stored == [], stored
    assert MARK not in base.keys_of(tree)
    assert "Reminder removed" in base.all_text(tree)
    print("PASS remove writes dr=true, cancels its notification and clears the local marker", flush=True)

    tree, records, stored = run("write-error", "tomorrow", status=403)
    assert one(records, "reminder_write")["body"] == {"r": TOMORROW, "mid": int(base.ID)}
    assert kinds(records) == ["reminder_write"], records
    assert stored is None, stored
    assert MARK not in base.keys_of(tree)
    assert "A reminder could not be set." in base.all_text(tree)
    print("PASS a rejected write leaves no confirmed marker", flush=True)

    tree, records, stored = run("rejected-edit", "tomorrow", status=403, existing=True)
    assert kinds(records) == ["reminder_schedule", "reminder_write"], records
    assert stored[0]["due"] == NEXT_WEEK and stored[0]["fired"] is False, stored
    assert MARK in base.keys_of(tree), base.keys_of(tree)
    assert "A reminder could not be set." in base.all_text(tree)
    print("PASS a rejected edit keeps the saved reminder and its existing schedule", flush=True)

    tree, records, stored = run("persisted", existing=True, open_menu=False)
    assert kinds(records) == ["reminder_schedule"], records
    assert one(records, "reminder_schedule") == scheduled(base.CHAT, base.ID, NEXT_WEEK)
    assert MARK in base.keys_of(tree), base.keys_of(tree)
    assert "Reminder ·" in base.all_text(tree)
    print("PASS a saved reminder marker reloads from the isolated cache and reschedules", flush=True)

    tree, records, stored = run("privacy", "tomorrow", privacy=True)
    schedule = one(records, "reminder_schedule")
    assert schedule == scheduled(base.CHAT, base.ID, TOMORROW, body="Reminder due"), records
    assert base.TEXT not in json.dumps(schedule), schedule
    print("PASS a reminder notification respects the message preview privacy setting", flush=True)

    tree, records, stored = run("due", "now")
    check_write(one(records, "reminder_write"), base.ID, {"r": START, "mid": int(base.ID)})
    assert kinds(records) == ["reminder_write", "reminder_schedule", "reminder_due"], records
    assert one(records, "reminder_schedule") == scheduled(base.CHAT, base.ID, START), records
    assert one(records, "reminder_due") == {"type": "reminder_due", "chat": base.CHAT,
                                             "messageId": base.ID, "at": START}, records
    assert stored[0]["fired"] is True, stored
    assert "Reminder due" in base.all_text(tree)
    print("PASS Now writes and fires exactly one due alert", flush=True)

    tree, records, stored = run("delete-clears", existing=True, own=True, due=START + 3000,
                                start=START, delete=True, advance=True)
    assert kinds(records) == ["reminder_schedule", "reminder_cancel"], records
    assert records[0] == scheduled(base.CHAT, base.ID, START + 3000), records
    assert records[1] == cancelled(base.CHAT, base.ID), records
    assert stored == [], stored
    assert MARK not in base.keys_of(tree), base.keys_of(tree)
    print("PASS deleting a message cancels its reminder before the due clock advances", flush=True)

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache = prepare(root, False, 200, True, due=START + 3000, start=START,
                             chat=OTHER_CHAT, message_id="m1", reply_root="m1", preview="Existing direct history")
        out1 = root / "first.jsonl"
        base.harness.run_case("reconcile-first", [{"t": 0.8, "type": "mark", "name": "scheduled"}], syn, cache, out1)
        first = [json.loads(line) for line in out1.read_text().splitlines() if line.strip()]
        first = [row for row in first if row.get("type", "").startswith("reminder_")]
        assert kinds(first) == ["reminder_schedule"], first
        assert first[0] == scheduled(OTHER_CHAT, "m1", START + 3000, body="Existing direct history"), first
        (syn / "reminder-clock.json").write_text(str(START + 5000))
        out2 = root / "second.jsonl"
        due_key = "teams-reminder-due-" + mid_key(OTHER_CHAT, "m1")
        tree = base.harness.run_case("reconcile-second", [
            {"t": 1.0, "type": "tap", "key": due_key, "wait_s": 10},
            {"t": 2.8, "type": "mark", "name": "jumped"},
        ], syn, cache, out2)
        second = [json.loads(line) for line in out2.read_text().splitlines() if line.strip()]
        second = [row for row in second if row.get("type", "").startswith("reminder_")]
        assert kinds(second) == ["reminder_cancel", "reminder_reconciled"], second
        assert second[0] == cancelled(OTHER_CHAT, "m1"), second
        assert second[1] == {"type": "reminder_reconciled", "chat": OTHER_CHAT, "messageId": "m1", "due": START + 3000}, second
        stored = json.loads((cache / "reminders.json").read_text())["payload"]
        assert stored[0]["fired"] is True, stored
        keys, text = base.keys_of(tree), base.all_text(tree)
        assert "Reminder due" in text and due_key in keys, text[:300]
        assert f"teams-search-highlight-{mid_key(OTHER_CHAT, 'm1')}" in keys, sorted(k for k in keys if "highlight" in k)
        assert "Existing direct history" in text, text[:300]
        print("PASS a restart reconciles overdue reminders once without a duplicate alert and jumps to the message", flush=True)


if __name__ == "__main__":
    main()

