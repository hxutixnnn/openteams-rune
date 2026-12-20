import datetime as dt
import json
import os
import pathlib
import sys
import tempfile
import time
import uuid

sys.dont_write_bytecode = True
import teams_reply_e2e as harness
from teams_new_chat_e2e import ADA, ME, seed, save
from teams_search_e2e import all_text, keys_of

OUT = pathlib.Path(os.environ.get("OWN_STATUS_PROOF_OUT", "target/own-status-proof"))
UPS = "https://emea.presence.teams.microsoft.com/"
AFD = "https://teams.cloud.microsoft/api/ups/emea/"
MT = "https://teams.cloud.microsoft/api/mt/synthetic/beta/users/"
NOTE = "Review <spec> & plan"
MARKER = "<pinnednote></pinnednote>"
NEVER = "9999-12-31T00:00:00.000Z"
START = "2099-09-15 08:30"
END = "2099-09-17 18:00"
REPLY = "On vacation until Friday"
CHOICES = {
    "Available": ("Available", ""), "Busy": ("Busy", "half"), "DoNotDisturb": ("Do not disturb", "two"),
    "BeRightBack": ("Be right back", "one"), "Away": ("Away", "today"), "Offline": ("Offline", "custom"),
}
CASES = ("profile", *CHOICES, "reset", "note-editor", "note-default", "note-one", "note-four", "note-today",
         "note-week", "note-custom", "clear", "office-editor", "schedule", "turn-off", "invalid-date", "invalid-range",
         "peer", "expired", "not-pinned", "denied", "office-denied", "bad-route")


def iso(value):
    return value.replace(" ", "T") + ":00.000Z"


def prepare(syn, cache, case):
    seed(syn, cache)
    chats = json.loads((syn / "chats.json").read_text())[::-1]
    (syn / "chats.json").write_text(json.dumps(chats))
    save(cache, "chats.json", chats)
    routes = {"unifiedPresence": UPS}
    if case != "Busy":
        routes["presenceUPS"] = "https://untrusted.example/ups/emea/" if case == "bad-route" else AFD
    (syn / "presence-routes.json").write_text(json.dumps({"regionGtms": routes}))

    def respond(name, body=None, code=200):
        (syn / f"{name}.json").write_text(json.dumps({"status": code, "body": body}))

    note = {"message": "<p>Heads down</p>" + MARKER, "expiry": NEVER}
    original = {"availability": "Busy", "forcedAvailability": {"expiry": iso(END)}}
    if case in ("clear", "reset", "profile", "denied", "peer"):
        original["note"] = note
    after = {"availability": case if case in CHOICES else "Available"}
    if case.startswith("note-"):
        after["note"] = {"message": "<p>Review &lt;spec&gt; &amp; plan</p>" + (MARKER if case != "note-default" else ""),
                         "expiry": iso(END)}
    peer = {"availability": "DoNotDisturb", "note": {
        "message": "<p>Testing &amp; writing</p>" + ("" if case == "not-pinned" else MARKER),
        "expiry": "2020-01-01T00:00:00.000Z" if case == "expired" else NEVER}}
    if case == "peer":
        peer["calendarData"] = {"isOutOfOffice": True, "outOfOfficeNote": "<p>Back tomorrow</p>"}
    for name, own in [("presence", original), ("presence-after", after)]:
        respond(name, [{"mri": ME, "status": 20000, "presence": own}, {"mri": ADA, "status": 20000, "presence": peer}])
    respond("presence-write", code=403 if case == "denied" else 200)
    office = {"status": "disabled", "internalReplyMessage": "", "externalReplyMessage": "", "externalAudience": "none"}
    if case in ("turn-off", "office-editor"):
        office.update(status="scheduled", internalReplyMessage=REPLY, scheduledStartDateTime=iso(START),
                      scheduledEndDateTime=iso(END), externalAudience="contactsOnly", externalReplyMessage="Away")
    respond("office", office)
    respond("office-write", code=403 if case == "office-denied" else 204)


def script(case):
    events, t = [], 0.92

    def tap(key, typed=None):
        nonlocal t
        events.append({"t": t, "type": "click", "key": key, "wait_s": 9})
        if typed:
            events.append({"t": t + .17, "type": "type", "text": typed})
        t += .45 + (.25 + .055 * len(typed) if typed else 0)

    if case not in ("peer", "expired", "not-pinned"):
        tap("teams-profile")
    if case in CHOICES or case == "denied":
        choice = "Away" if case == "denied" else case
        tap("teams-status-set-" + choice)
        duration = CHOICES[choice][1]
        if duration:
            tap("teams-status-time-" + duration)
        if duration == "custom":
            tap("teams-status-custom", END)
        tap("teams-status-submit")
    elif case == "reset":
        tap("teams-status-reset")
    elif case.startswith("note-") or case in ("clear", "invalid-date"):
        tap("teams-status-message")
        if case == "clear":
            tap("teams-status-reset")
        else:
            tap("teams-status-text", NOTE)
            if case != "note-default":
                tap("teams-status-pin")
            duration = "custom" if case in ("invalid-date", "note-editor") else case.split("-")[1]
            tap("teams-status-time-" + duration)
            if duration == "custom":
                tap("teams-status-custom", "2099-02-29 12:00" if case == "invalid-date" else END)
            if case != "note-editor":
                tap("teams-status-submit")
    elif case in ("office-editor", "schedule", "turn-off", "invalid-range", "office-denied"):
        tap("teams-status-office")
        if case == "turn-off":
            tap("teams-status-reset")
        elif case != "office-editor":
            tap("teams-status-reply", REPLY)
            tap("teams-status-start", START)
            tap("teams-status-end", START if case == "invalid-range" else END)
            tap("teams-status-submit")
    return events + [{"t": t + .72, "type": "mark", "name": case}]


def check_expiry(value, preset, before, after):
    if preset in ("custom", "default"):
        assert value == (iso(END) if preset == "custom" else NEVER), value
        return
    when = dt.datetime.fromisoformat(value.replace("Z", "+00:00"))
    now = dt.datetime.fromtimestamp(before / 1000, dt.timezone.utc)
    if preset == "today":
        assert when == now.replace(hour=23, minute=59, second=59, microsecond=999000), when
    elif preset == "week":
        assert when == (now + dt.timedelta(days=(5 - now.weekday()) % 7)).replace(
            hour=0, minute=0, second=0, microsecond=0), when
    else:
        delta = {"half": 30, "one": 60, "two": 120, "four": 240}[preset] * 60000
        assert before <= round(when.timestamp() * 1000) - delta <= after


def check(case, tree, requests, before, after):
    keys, text = keys_of(tree), all_text(tree)
    by_key = {el.get("key"): el.get("text") for el in tree["elements"] if el.get("key")}
    assert "teams-profile" in keys
    if case == "bad-route":
        assert not requests and "Could not load your Teams status." in text
        return
    base = UPS if case == "Busy" else AFD
    reads, writes, offices = [], [], []
    for request in requests:
        url, headers = request["url"], request["headers"]
        assert "Authorization" not in headers and "x-skypetoken" not in headers
        assert headers["x-ms-client-type"] == "web" and uuid.UUID(headers["x-ms-session-id"]).version == 4
        if url.startswith(MT):
            offices.append(request)
            continue
        assert headers["x-ms-client-user-agent"] == "Teams-V2-Web" and headers["Content-Type"] == "application/json"
        assert uuid.UUID(headers["x-ms-correlation-id"]).version == 4
        if url == base + "v1/presence/getpresence/":
            assert request["method"] == "POST" and request["body"] == [{"mri": ME}, {"mri": ADA}], request
            reads.append(request)
        else:
            assert request["method"] == "PUT"
            writes.append(request)
    assert reads
    if case in CHOICES or case in ("reset", "denied"):
        write, = writes
        assert write["url"] == base + "v1/me/forceavailability/"
        if case == "reset":
            assert "body" not in write and "Status reset" in text and by_key["teams-own-availability"] == "Available"
        else:
            choice = case if case != "denied" else "Away"
            label, duration = CHOICES[choice]
            expected = {"availability": choice}
            if choice == "Offline":
                expected["activity"] = "OffWork"
            if duration:
                expected["desiredExpirationTime"] = write["body"]["desiredExpirationTime"]
                check_expiry(expected["desiredExpirationTime"], duration, before, after)
            assert write["body"] == expected
            if case == "denied":
                assert "teams-status-error" in keys and by_key["teams-own-availability"] == "Busy" and "Status updated" not in text
            else:
                assert by_key["teams-own-availability"] == label and "Status updated" in text, text
    elif case == "clear" or case.startswith("note-") and case != "note-editor":
        write, = writes
        assert write["url"] == base + "v1/me/publishnote"
        if case == "clear":
            assert write["body"] == {"message": ""} and "Status message cleared" in text and "teams-own-message" not in keys
        else:
            value = write["body"]["expiry"]
            check_expiry(value, case.split("-")[1], before, after)
            assert write["body"] == {"message": "<p>Review &lt;spec&gt; &amp; plan</p>" +
                                     (MARKER if case != "note-default" else ""), "expiry": value}
            assert by_key["teams-own-message"] == NOTE and "Status message updated" in text, text
    else:
        assert not writes, writes
    assert len(reads) == (2 if writes and case != "denied" else 1)
    if case in ("office-editor", "schedule", "turn-off", "invalid-range", "office-denied"):
        fetch = offices.pop(0)
        assert fetch["url"] == MT + "automaticRepliesSetting" and fetch["method"] == "GET" and "body" not in fetch
        if case == "office-editor":
            assert "Automatic replies scheduled" in text and REPLY in text and START in text and END in text, text
        elif case == "invalid-range":
            assert "End must be after start" in text
        else:
            write = offices.pop(0)
            assert write["method"] == "POST" and write["url"] == MT + "updateAutomaticRepliesSetting"
            assert write["headers"]["Content-Type"] == "application/json;charset=UTF-8"
            if case == "turn-off":
                assert write["body"] == {"status": "disabled", "internalReplyMessage": REPLY,
                                         "externalAudience": "contactsOnly", "externalReplyMessage": "Away"}
                assert "Automatic replies turned off" in text
            else:
                assert write["body"] == {"status": "scheduled", "internalReplyMessage": REPLY,
                                         "externalAudience": "none", "externalReplyMessage": "",
                                         "scheduledStartDateTime": iso(START), "scheduledEndDateTime": iso(END)}
                if case == "office-denied":
                    assert "teams-status-error" in keys and REPLY in text and "teams-own-office" not in keys
                else:
                    assert "teams-own-office" in keys and "Out of office scheduled" in text
    assert not offices
    if case == "profile":
        assert all(key in keys for key in ["teams-status-set-" + k for k in CHOICES])
        assert "Reset status" in text and "Heads down" in text
    if case == "note-editor":
        assert "Show when people message me" in text and "Clear status message after" in text and END in text
    if case == "invalid-date":
        assert "Choose a future local date and time." in text
    if case in ("peer", "expired", "not-pinned"):
        assert "Do not disturb" in text and "teams-header-presence" in keys
        assert ("teams-status-banner-text" in keys) == (case == "peer")
        assert ("Testing & writing" in text) == (case != "expired")
        if case == "peer":
            assert by_key["teams-status-banner-text"] == "Testing & writing" and "Back tomorrow" in text
            assert by_key["teams-own-message"] == "Heads down" and MARKER not in text


def run(case):
    with tempfile.TemporaryDirectory() as td:
        syn, cache = pathlib.Path(td) / "server", pathlib.Path(td) / "cache"
        prepare(syn, cache, case)
        outbound = OUT / f"{case}.jsonl"
        outbound.write_text("")
        before = time.time_ns() // 1_000_000
        tree = harness.run_case(case, script(case), syn, cache, outbound)
        after = time.time_ns() // 1_000_000
        calls = [json.loads(line) for line in outbound.read_text().splitlines()]
        check(case, tree, [r for r in calls if r["type"] == "own_status"], before, after)
        print(f"PASS {case}: own status", flush=True)


if __name__ == "__main__":
    os.environ["TZ"] = "UTC"
    OUT.mkdir(parents=True, exist_ok=True)
    harness.OUT = OUT
    for case in CASES:
        run(case)
