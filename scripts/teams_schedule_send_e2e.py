import datetime as dt
import json
import os
import pathlib
import sys
import tempfile
import time

sys.dont_write_bytecode = True
import teams_drafts_e2e as harness
from teams_formatting_e2e import A, B, Steps, digest
from teams_pin_fixtures import BASE, acknowledged, push, result, store

OUT = pathlib.Path(os.environ.get("SCHEDULE_PROOF_OUT", "target/schedule-send-proof"))
DRAFTS = BASE + "users/ME/drafts"
VIEW = DRAFTS + "?view=msnp24Equivalent|supportsMessageProperties&pageSize=200"
ME = "8:orgid:synthetic-account"
FIRST = "After the review"
SECOND = "Revised agenda"
NOW = dt.datetime.now(dt.timezone.utc)
WHEN = (NOW + dt.timedelta(days=2)).replace(hour=14, minute=35, second=0, microsecond=0)
LATER = WHEN + dt.timedelta(days=7, minutes=10)
CREATES = ("picker", "cancel", "past", "invalid", "too-far", "create", "create-edit", "formatted", "create-error",
           "unknown", "discard", "switch", "new-draft", "ordinary-after")
EXISTING = ("reload", "private", "other-chat", "next", "edit", "reschedule", "edit-error", "delete", "delete-error",
            "now", "cancel-error", "send-error", "overdue", "list-error", "live-create", "live-update", "live-delete",
            "live-delivery")


def local(when):
    return when.strftime("%Y-%m-%d %H:%M")


def millis(when):
    return str(int(when.timestamp() * 1000))


def iso(when):
    return when.strftime("%Y-%m-%dT%H:%M:00.000Z")


def item(mid="123456", content=FIRST, chat=A, when=WHEN):
    return {"id": mid, "clientmessageid": "940000" + mid, "from": ME, "innerThreadId": chat,
            "content": content, "messagetype": "Text", "threadtype": "streamofdrafts", "conversationid": "drafts",
            "draftType": "ScheduledDraft", "draftDetails": {"sendAt": millis(when)},
            "properties": {"importance": "high", "formatVariant": "TEAMS", "mentions": "[]", "files": "[]"}}


def seed(syn, cache, name):
    harness.seed(syn, cache)
    items = [] if name in CREATES or name in ("private", "live-create") else [item()]
    if name in ("overdue", "live-delivery"):
        items = [item(when=WHEN - dt.timedelta(days=5))]
    if name == "private":
        items = [dict(item("1", "Peer draft"), **{"from": "8:orgid:sam-1"}),
                 item("2", "Wrong conversation", B), dict(item("3", "Roamed draft"), draftType="RegularDraft"),
                 dict(item("4", "Deleted draft"), properties={"deletetime": "123"}),
                 dict(item("5", "No send time"), draftDetails={}), item("../7", "Bad id")]
    meta = {}
    if name in ("other-chat", "next"):
        meta = {"backwardLink": "https://untrusted.example/path", "syncState": "link?syncState=next/page&x=1"}
        second = dict(item("654321", SECOND, B if name == "other-chat" else A),
                      draftDetails={"sendAt": iso(LATER)})
        result(syn, "schedule-list-1", {"messages": [item(), second]})
    result(syn, "schedule-list-0", {"messages": items, "_metadata": meta}, 403 if name == "list-error" else 200)
    store(syn / "schedule-create.json", {"status": 403 if name in ("create-error", "discard") else 201,
                                          "location": None if name == "unknown" else DRAFTS + "/789012"})
    result(syn, "schedule-update", status=409 if name == "edit-error" else 204)
    result(syn, "schedule-delete", status=403 if name in ("delete-error", "cancel-error") else 204)
    store(syn / "schedule-send.json", {"status": 503 if name == "send-error" else 201,
                                        "location": BASE + f"users/ME/conversations/{A}/messages/222"})


def actions(name):
    steps = Steps()

    def replace(key, text):
        steps.click(key)
        steps.key("a")
        steps.type(text)

    if name in CREATES:
        steps.click()
        if name == "formatted":
            steps.key("b")
        steps.type(FIRST)
        steps.tap("teams-schedule")
        if name == "cancel":
            steps.tap("schedule-cancel")
        elif name != "picker":
            value = {"invalid": "2099-02-29 10:00", "past": "2000-01-01 12:30",
                     "too-far": local(WHEN + dt.timedelta(days=121))}.get(name, local(WHEN))
            replace("schedule-time", value)
            steps.tap("schedule-confirm", .62)
            if name == "discard":
                steps.tap("schedule-delete")
                steps.tap("schedule-confirm")
            if name == "create-edit":
                steps.tap("schedule-edit")
                replace("schedule-text", SECOND)
                steps.tap("schedule-confirm")
            if name == "switch":
                steps.select_chat(B)
            if name in ("ordinary-after", "new-draft"):
                steps.click()
                steps.type(SECOND)
                if name == "ordinary-after":
                    steps.send()
    if name == "other-chat":
        steps.select_chat(B)
    if name == "next":
        steps.tap("schedule-next")
    if name in ("edit", "edit-error", "reschedule", "delete", "delete-error", "now", "cancel-error", "send-error"):
        if name == "edit":
            steps.click()
            steps.type("Independent draft")
        key = {"cancel-error": "now", "send-error": "now"}.get(name, name.split("-")[0])
        steps.tap("schedule-" + key)
        if key == "edit":
            replace("schedule-text", SECOND)
        if key == "reschedule":
            replace("schedule-time", local(LATER))
        steps.tap("schedule-confirm", .7)
    if name.startswith("live-"):
        steps.t += 1.4
    steps.t += .5
    steps.add("mark", name=name)
    return steps.actions


def check(name, tree, lines, cache):
    text = harness.all_text(tree)
    keys = harness.keys_of(tree)
    events = [line for line in lines if line.get("type", "").startswith("schedule-")]
    reads = [e for e in events if e["method"] == "GET"]
    writes = [e for e in events if e["method"] != "GET"]
    ordinary = [e for e in lines if e.get("messageType")]
    assert reads and reads[0]["url"] == VIEW + "&startTime=1", events
    assert all(e["headers"]["X-MS-Migration"] == "True" and "Authorization" not in e["headers"] for e in events)
    assert all(e["headers"]["content-type"] == "application/json" for e in writes if e["body"] is not None)
    assert len(ordinary) == (1 if name == "ordinary-after" else 0), ordinary
    if ordinary:
        assert ordinary[0]["content"] == SECOND and ordinary[0]["chat"] == A, ordinary
    if name in ("next", "other-chat"):
        assert reads[1]["url"] == VIEW + "&syncState=next%2Fpage&startTime=1", reads
        assert SECOND in text and FIRST not in text and local(LATER) in text, text
    if name.startswith("live-"):
        assert len(reads) >= 2, reads
    if name in ("picker", "past", "invalid", "too-far"):
        assert not writes and "schedule-card" in keys and "Send at scheduled time" in text, text
        expected = {"picker": "Only you can see", "past": "future time", "invalid": "valid local", "too-far": "120 days"}
        assert expected[name] in text, text
    elif name in ("cancel", "private", "list-error", "live-delete"):
        assert not writes and "schedule-content" not in keys and "schedule-card" not in keys, text
        if name == "cancel":
            assert FIRST in text, text
        elif name == "list-error":
            assert "Could not load scheduled messages" in text, text
        else:
            assert "draft" not in text.lower() and FIRST not in text and "Wrong conversation" not in text, text
    elif name in CREATES:
        create, *rest = writes
        assert create["method"] == "POST" and create["url"] == DRAFTS, create
        data = create["body"]
        message = data["message"]
        assert data == {"draftType": "ScheduledDraft", "innerThreadId": A, "draftDetails": {"sendAt": millis(WHEN)},
                        "message": message}, data
        assert message["conversationid"] == message["innerThreadId"] == A and message["from"] == ME, message
        assert message["draftDetails"] == {"sendAt": iso(WHEN)} and message["threadtype"] == "streamofdrafts", message
        assert message["properties"]["draftId"] == message["clientmessageid"] and message["id"] == "-1", message
        assert message["content"] == (f"<p><strong>{FIRST}</strong></p>" if name == "formatted" else FIRST), message
        failed = name in ("create-error", "unknown")
        local_copy = json.loads((cache / "schedule-unconfirmed.json").read_text())["payload"]
        assert len(local_copy) == int(failed), local_copy
        if not ordinary:
            assert not (cache / "outbox.json").exists()
        if name == "create-edit":
            update, = rest
            msg = update["body"]["message"]
            assert update["method"] == "PUT" and update["url"] == DRAFTS + "/789012"
            assert msg["id"] == msg["properties"]["draftId"] == "789012" and msg["content"] == SECOND
            assert msg["conversationid"] == "drafts" and msg["conversationLink"] == "v1/users/ME/drafts"
            assert msg["clientmessageid"] == message["clientmessageid"] and SECOND in text and FIRST not in text
            return
        assert not rest, rest
        if name in ("switch", "discard"):
            assert FIRST not in text and "schedule-content" not in keys, text
        elif failed:
            assert FIRST in text and "Local copy" in text and "did not confirm" in text and "schedule-now" not in keys, text
        else:
            assert text.count(FIRST) == 1 and local(WHEN) in text and "Only you" in text, text
            assert "schedule-now" in keys and "schedule-card" not in keys, keys
            if name in ("new-draft", "ordinary-after"):
                assert SECOND in text, text
            assert FIRST not in (cache / f"chat-{digest(A)}.json").read_text()
    elif name in ("edit", "edit-error", "reschedule"):
        update, = writes
        assert update["url"] == DRAFTS + "/123456" and update["method"] == "PUT", update
        msg = update["body"]["message"]
        when = LATER if name == "reschedule" else WHEN
        assert msg["id"] == msg["properties"]["draftId"] == "123456" and msg["properties"]["importance"] == "high", msg
        assert msg["content"] == (FIRST if name == "reschedule" else SECOND), msg
        assert update["body"]["draftDetails"]["sendAt"] == millis(when) and msg["draftDetails"]["sendAt"] == iso(when)
        assert (SECOND if name == "edit" else FIRST) in text and local(when) in text, text
        if name == "edit":
            assert "Independent draft" in text and FIRST not in text, text
        if name == "edit-error":
            assert SECOND not in text and "did not confirm" in text, text
    elif name in ("delete", "delete-error", "now", "cancel-error", "send-error"):
        delete, *rest = writes
        assert delete["url"] == DRAFTS + "/123456" and delete["method"] == "DELETE" and delete["body"] is None, writes
        if name in ("now", "send-error"):
            send, = rest
            assert send["url"] == BASE + f"users/ME/conversations/{A}/messages" and send["method"] == "POST", send
            assert send["body"]["content"] == FIRST and send["body"]["properties"]["importance"] == "high"
            assert all(key not in json.dumps(send["body"]) for key in ("draftId", "sendAt", "draftDetails", "streamofdrafts"))
        else:
            assert not rest, rest
        if name in ("delete-error", "cancel-error"):
            assert "did not confirm" in text and FIRST in text and "schedule-now" in keys, text
        elif name == "send-error":
            assert "Schedule cancelled" in text and "Local copy" in text and FIRST in text and "schedule-now" not in keys, text
        else:
            assert "schedule-content" not in keys, text
    else:
        assert not writes, writes
        if name == "overdue":
            assert "Awaiting delivery" in text, text
        if name == "live-delivery":
            assert "schedule-content" not in keys and text.count(FIRST) == 1 and "Only you" not in text, text
        if name in ("reload", "live-create", "live-update"):
            expected = SECOND if name == "live-update" else FIRST
            assert expected in text and "Only you" in text and "Scheduled" in text, text
            assert {"schedule-edit", "schedule-reschedule", "schedule-now", "schedule-delete"} <= keys


def run(name):
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        syn, cache, wire = root / "synthetic", root / "cache", OUT / f"{name}.jsonl"
        cache.mkdir()
        wire.write_text("")
        seed(syn, cache, name)
        worker = None
        if name == "live-delivery":
            resource = {"id": "700001", "conversationid": A, "from": ME, "messagetype": "Text",
                        "content": FIRST, "properties": {"draftId": "123456"}}

            def deliver():
                result(syn, "schedule-list-0", {"messages": []})
                store(syn / "messages" / f"{A}.json", {"messages": [
                    dict(resource, originalArrivalTime=iso(NOW), imDisplayName="Synthetic User")]})

            worker = push(syn, wire, "messaging", {"resourceType": "NewMessage", "resource": resource}, deliver)
        elif name.startswith("live-"):
            operation = {"live-create": "NewDraft", "live-update": "UpdateDraft", "live-delete": "DeleteDraft"}[name]
            updated = item(content=SECOND if name == "live-update" else FIRST)
            event = {"resourceType": operation, "resource": updated}
            payload = {"messages": [] if name == "live-delete" else [updated]}
            worker = push(syn, wire, "messaging", event, lambda: result(syn, "schedule-list-0", payload))
        tree = harness.run_case(name, actions(name), syn, cache, wire)
        if worker:
            worker.join(2)
            acknowledged(wire)
        check(name, tree, [json.loads(line) for line in wire.read_text().splitlines()], cache)
        print(f"PASS {name}: schedule send", flush=True)


if __name__ == "__main__":
    os.environ["TZ"] = "UTC"
    time.tzset()
    OUT.mkdir(parents=True, exist_ok=True)
    harness.OUT = OUT
    cases = CREATES + EXISTING
    for case in cases:
        run(case)
    print(f"ALL SCHEDULE SEND E2E CHECKS PASSED ({len(cases)}/{len(cases)})")
