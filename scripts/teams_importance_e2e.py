import json
import os
import pathlib
import sys
import tempfile
import threading
import time

sys.dont_write_bytecode = True
import teams_drafts_e2e as harness
from teams_formatting_e2e import A, B, Steps, digest
from teams_pin_fixtures import BASE, CONNECT, alerts, favorites, result, sid, store

OUT = pathlib.Path(os.environ.get("IMPORTANCE_PROOF_OUT", "target/importance-proof"))
START = 1797153600000
SELF = "8:orgid:synthetic-account"
PEER = "8:orgid:sam-1"
PICKER = "teams-delivery-options"


def message(at, importance, sender=PEER, **properties):
    return {"id": str(at), "from": {"mri": sender}, "imDisplayName": "Sam Sample" if sender == PEER else "Synthetic User",
            "content": "Release window " + str(at), "originalArrivalTime": str(at), "messageType": "Text",
            "properties": {"importance": importance, **properties}}


def chat(cid, last, read=True, **fields):
    return {"id": cid, "title": "Alpha Standup" if cid == A else "Beta Design", "threadType": "chat",
            "members": [{"mri": SELF, "displayName": "Synthetic User"}, {"mri": PEER, "displayName": "Sam Sample"}],
            "isRead": read, "lastMessage": last, **fields}


def records(path):
    return [json.loads(line) for line in path.read_text().splitlines(keepends=True) if line.endswith("\n")]


def choose(steps, mode):
    steps.tap(PICKER)
    steps.tap("popup-item-" + mode)


def post(steps, value):
    steps.click()
    steps.type(value)
    steps.send()


def reminder_clock(name, syn, path):
    frames = syn / "realtime.frames"
    frames.write_text("1::\n" + CONNECT + "\n2::\n")
    clock = syn / "importance-clock.json"
    store(clock, START)
    errors = []

    def events(kind):
        return [row for row in records(path) if row.get("type") == kind]

    def wait(predicate):
        for _ in range(625):
            if predicate():
                return
            time.sleep(.016)
        raise AssertionError((name, records(path)[-5:]))

    def dispatch(seq, resource, kind="NewMessage"):
        payload = {"resourceType": kind, "resource": resource}
        request = {"id": seq, "method": "POST", "url": "/v4/u/fixture/messaging",
                   "headers": {"trouter-request": f"req-{seq}"}, "body": json.dumps(payload)}
        with frames.open("a") as stream:
            stream.write("3:::" + json.dumps(request) + "\n")
        wait(lambda: any(row["frame"].startswith("3:::") and json.loads(row["frame"][4:])["id"] == seq
                         for row in events("trouter_frame")))

    def send():
        try:
            wait(lambda: events("trouter_register") and events("reaction_window") and events("chat_settings"))
            event = {"conversationid": B, "id": str(START), "messagetype": "RichText/Html", "from": PEER,
                     "originalarrivaltime": str(START), "properties": {"importance": "urgent"}}
            feed = {"conversationid": "48:notifications", "id": str(START + 1),
                    "properties": {"activity": {"activityType": "priority", "sourceThreadId": B,
                     "sourceMessageId": str(START), "sourceUserId": PEER, "targetUserId": SELF}}}
            dispatch(1, feed if name == "other-device" else event)
            wait(lambda: events("urgent_notification"))
            dispatch(2, feed)
            store(clock, START + 119999)
            time.sleep(.22)
            assert len(events("urgent_notification")) == 1, events("urgent_notification")
            store(clock, START + 120000)
            wait(lambda: len(events("urgent_notification")) >= 2)
            if name == "cadence":
                for i in range(2, 10):
                    store(clock, START + i * 120000)
                    wait(lambda: len(events("urgent_notification")) >= i + 1)
                store(clock, START + 1200000)
                time.sleep(.20)
                dispatch(3, feed)
                store(clock, START + 1320000)
            else:
                if name == "other-device":
                    dispatch(3, {"conversationid": B, "messagetype": "ThreadActivity/MemberConsumptionHorizonUpdate",
                                 "content": json.dumps({"user": SELF, "consumptionhorizon": f"{START};0;0"})})
                elif name == "deleted":
                    dispatch(3, {**event, "properties": {"deletetime": str(START + 1)}}, "MessageUpdate")
                elif name == "open-read":
                    wait(lambda: events("urgent_ack"))
                time.sleep(.18)
                store(clock, START + 240000)
                time.sleep(.18)
                store(clock, START + 360000)
        except Exception as error:
            errors.append(error)

    worker = threading.Thread(target=send, daemon=True)
    worker.start()
    return worker, errors


def run(name):
    with tempfile.TemporaryDirectory() as tmp:
        syn, cache = pathlib.Path(tmp) / "server", pathlib.Path(tmp) / "cache"
        cache.mkdir()
        harness.seed(syn, cache)
        path = OUT / (name + ".jsonl")
        path.write_text("")
        favorites(syn, [])
        alerts(syn, [B] if name == "cadence" else [])
        result(syn, "urgent_ack", status=403 if name == "denied" else 200)
        steps = Steps()
        server = syn / "messages" / (A + ".json")
        row = lambda at: "msg_teams" + digest(f"{A}\n{at}")[:24]
        live = name in ("cadence", "other-device", "open-read", "deleted")
        if live:
            if name == "open-read":
                store(syn / "messages" / (B + ".json"), {"messages": [message(START, "urgent")]})
                steps.t = 1.55
                steps.select_chat(B)
            worker, errors = reminder_clock(name, syn, path)
            steps.t = 4.0
        elif name in ("picker", "large-chat"):
            if name == "large-chat":
                chats = json.loads((syn / "chats.json").read_text())
                chats[0]["members"] += [{"id": f"id-{i}", "name": f"Person {i}"} for i in range(19)]
                store(syn / "chats.json", chats)
                cache_chats = json.loads((cache / "chats.json").read_text())
                cache_chats["payload"] = chats
                store(cache / "chats.json", cache_chats)
                steps.t = 4.0
            steps.tap(PICKER)
        elif name in ("important", "urgent", "manual-reset", "reset", "draft", "warning", "retry"):
            choose(steps, "important" if name == "important" else "urgent")
            if name == "manual-reset":
                choose(steps, "standard")
            if name == "draft":
                steps.click()
                steps.type("Private")
                steps.select_chat(B)
                post(steps, "Routine")
                steps.select_chat(A)
                steps.send()
            elif name != "warning":
                post(steps, "Check now")
                if name == "reset":
                    post(steps, "Follow up")
        elif name == "reply":
            steps.tap("teams-menu-" + row("m1"))
            steps.tap("popup-item-reply")
            choose(steps, "important")
            post(steps, "Following up")
        elif name == "formatted":
            steps.click()
            steps.type("Urgent and bold")
            steps.key("a")
            steps.key("b")
            choose(steps, "urgent")
            steps.send()
        elif name == "edit":
            store(server, {"messages": [message(START, "urgent", SELF)]})
            choose(steps, "important")
            steps.tap("teams-menu-" + row(START))
            steps.tap("popup-item-edit")
            steps.click()
            steps.key("a")
            steps.type("Corrected")
            steps.send()
            post(steps, "Separate")
        elif name in ("received", "denied", "acknowledged"):
            acks = [{"key": "acks", "users": [{"mri": SELF if name == "acknowledged" else PEER, "time": START}]}]
            store(server, {"messages": [message(START - 1, 2), message(START, 3, emotions=acks),
                   message(START + 1, "low"), message(START + 2, "urgent", SELF),
                   message(START + 3, "urgent", deletetime="123")]})
        elif name == "viewport":
            rows = [message(START + i * 1000, "urgent" if i in (0, 40) else "") for i in range(41)]
            store(server, {"messages": rows})
        elif name in ("catalog", "horizons"):
            inactive = chat(B, message(START - 1, "high"))
            if name == "horizons":
                inactive = chat(B, message(START - 1, ""), False, lastUrgentMessageTime=str(START - 2),
                                lastImportantMessageTime=str(START - 4), consumptionHorizon={"originalArrivalTime": str(START - 3)})
            store(syn / "chat-page.json", {"items": [chat(A, message(START, "urgent")), inactive]})
        elif name in ("catch-up", "already-read"):
            store(syn / "importance-clock.json", START)
            acks = [{"key": "acks", "users": [{"mri": SELF}]}] if name == "already-read" else []
            store(syn / "chat-page.json", {"items": [chat(A, message(START - 1, "")),
                   chat(B, message(START, "urgent", emotions=acks), False)]})
        else:
            raise ValueError(name)
        steps.t += .45
        steps.add("mark", name=name)
        if name == "retry":
            os.environ["OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL"] = "offline|1"
            os.environ["OPENTEAMS_RUNE_SYNTHETIC_OUTBOX_BACKOFF_MS"] = "100"
        try:
            tree = harness.run_case(name, steps.actions, syn, cache, path)
        finally:
            if name == "retry":
                del os.environ["OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL"]
                del os.environ["OPENTEAMS_RUNE_SYNTHETIC_OUTBOX_BACKOFF_MS"]
        if live:
            worker.join(1)
            assert not worker.is_alive() and not errors, errors
        text = harness.all_text(tree)
        keys = harness.keys_of(tree)
        logs = records(path)
        sends = [e["body"] for e in logs if e.get("type") in (None, "edit") and e.get("messageType")]
        assert all(body["type"] == "Message" for body in sends)
        actual = [(m["conversationid"], m["properties"]["importance"]) for m in sends]
        expected = {
            "important": [(A, "high")], "urgent": [(A, "urgent")], "retry": [(A, "urgent")],
            "manual-reset": [(A, "")], "reset": [(A, "urgent"), (A, "")],
            "draft": [(B, ""), (A, "urgent")], "reply": [(A, "high")], "edit": [(A, "urgent"), (A, "high")],
            "formatted": [(A, "urgent")],
        }.get(name, [])
        assert actual == expected, (name, actual, expected, text)
        if expected:
            assert "teams-compose-importance" not in keys, name
            if name == "draft":
                assert [m["content"] for m in sends] == ["Routine", "Private"]
            if name == "reply":
                assert json.loads(sends[0]["properties"]["qtdMsgs"])[0]["messageId"] == "m1"
            if name == "formatted":
                assert sends[0]["content"] == "<p><strong>Urgent and bold</strong></p>" and "URGENT" in text
            if name == "edit":
                assert sends[0]["id"] == str(START) and sends[0]["content"] == "Corrected"
            if name in ("important", "urgent", "retry", "manual-reset"):
                assert ("IMPORTANT!" in text) == (name == "important"), text
                assert ("URGENT" in text) == (name in ("urgent", "retry")), text
                assert ("teams-chat-importance-" + sid(A) in keys) == (name != "manual-reset"), keys
        elif name in ("picker", "large-chat"):
            assert all(value in text for value in ("Standard", "Mark as important", "Urgent")), text
            assert ("Urgent unavailable" in text) == (name == "large-chat")
        elif name == "warning":
            assert "URGENT" in text and "every 2 minutes for 20 minutes or until read" in text, text
        elif name in ("received", "acknowledged", "denied"):
            markers = {key for key in keys if key.startswith("teams-importance-")}
            assert markers == {"teams-importance-" + row(START + n) for n in (-1, 0, 2)}, (name, markers, text)
            assert "IMPORTANT!" in text and "URGENT" in text and "acks" not in text, text
            assert ("Could not acknowledge an urgent message." in text) == (name == "denied"), text
        elif name == "viewport":
            assert "teams-importance-" + row(START + 40000) in keys and "teams-importance-" + row(START) not in keys
        elif name in ("catalog", "horizons"):
            marks = {e["key"]: e.get("text") for e in tree["elements"] if (e.get("key") or "").startswith("teams-chat-importance-")}
            assert marks == {"teams-chat-importance-" + sid(A): "!!",
                             "teams-chat-importance-" + sid(B): "!" if name == "catalog" else "!!"}, marks
        acks = [e for e in logs if e.get("type") == "urgent_ack"]
        if name in ("received", "denied", "open-read", "viewport"):
            ack, = acks
            chat_id = B if name == "open-read" else A
            viewed = START + 40000 if name == "viewport" else START
            assert ack["url"] == BASE + f"users/ME/conversations/{chat_id}/messages/{viewed}/properties?name=emotions", ack
            assert ack["method"] == "PUT" and ack["headers"]["X-MS-Migration"] == "True"
            stamp = ack["body"]["emotions"]["value"]
            assert ack["body"] == {"emotions": {"key": "acks", "value": stamp}}
            assert abs(stamp - time.time() * 1000) < 15000
        else:
            assert not acks, acks
        notifications = [(e["chat"], e["messageId"], e["at"]) for e in logs if e.get("type") == "urgent_notification"]
        count = 10 if name == "cadence" else 2 if live else 1 if name == "catch-up" else 0
        assert notifications == [(B, str(START), START + 120000 * i) for i in range(count)], notifications
        assert not any(e.get("type") == "notification" for e in logs)
        print(f"PASS {name}: importance", flush=True)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    harness.OUT = OUT
    os.environ["OPENTEAMS_RUNE_SYNTHETIC_ENVELOPE"] = "1"
    cases = ["picker", "important", "urgent", "warning", "reset", "manual-reset", "draft", "retry", "reply", "edit", "formatted",
             "received", "acknowledged", "denied", "viewport", "catalog", "horizons", "large-chat", "cadence", "other-device",
             "open-read", "deleted", "catch-up", "already-read"]
    for case in cases:
        run(case)
    print(f"ALL IMPORTANCE E2E CHECKS PASSED ({len(cases)}/{len(cases)})")
