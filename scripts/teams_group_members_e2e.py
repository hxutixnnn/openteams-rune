import hashlib
import json
import os
import pathlib
import sys
import tempfile
import time
from urllib.parse import quote

sys.dont_write_bytecode = True
import teams_reply_e2e as harness
from teams_new_chat_e2e import ADA, EXISTING, GROUP, ME, SAM, SEARCH, TAY, THREADS, save, seed
from teams_search_e2e import all_text, keys_of

OUT = pathlib.Path(os.environ.get("GROUP_MEMBERS_PROOF_OUT", "target/group-members-proof"))
CHAT = "19:previous@thread.v2"
TITLE = "Design review"
RENAMED = "Plan & ship"
THREAD = THREADS + "/" + quote(CHAT, safe="")
DIRECTORY = SEARCH.replace("includeDLs=true", "includeDLs=false").replace(
    "skypeTeamsInfo=true&source=newChat", "includeChats=true&skypeTeamsInfo=true&source=addToChat")
HEADERS = {"X-MS-Migration": "True", "X-Ms-Test-User": "False"}
PAT = "8:orgid:00000000-0000-0000-0000-000000000044"
CASES = ("rename", "add-none", "add-days", "add-all", "remove", "leave", "list-leave",
         "direct", "activity", "options", "existing", "invalid-days", "cancel", "denied", "partial")


def digest(value):
    return hashlib.sha256(value.encode()).hexdigest()[:24]


def seed_activity(syn):
    rows = []
    for kind, actor, extra in [
        ("TopicUpdate", SAM, "<value>Plan &amp; ship</value>"),
        ("AddMember", SAM, f"<target>{PAT}</target><target>{TAY}</target><sharehistorytime>-1</sharehistorytime>"),
        ("DeleteMember", SAM, f"<target>{PAT}</target>"),
        ("DeleteMember", TAY, f"<target>{TAY}</target>"),
        ("AddMember", ME, f"<target>{TAY}</target>"),
    ]:
        data = f"<initiator>{actor}</initiator>{extra}<detailedtargetinfo><id>{PAT}</id><friendlyName>Pat Smith</friendlyName></detailedtargetinfo>"
        rows.append({"id": str(1796893200000 + len(rows)), "messageType": "ThreadActivity/" + kind,
                     "content": f"<{kind.lower()}>{data}</{kind.lower()}>", "from": actor,
                     "originalArrivalTime": f"2026-12-10T09:00:0{len(rows)}Z"})
    rows.append({"id": "1796893300000", "messageType": "RichText/Html", "imDisplayName": "Sam Sample", "from": SAM,
                 "originalArrivalTime": "2026-12-10T09:01:40Z", "content": "<p>Ordinary chat message</p>"})
    (syn / "messages" / f"{CHAT}.json").write_text(json.dumps({"messages": rows}))


def prepare(syn, cache, case):
    seed(syn, cache)
    chats = json.loads((syn / "chats.json").read_text())
    chats[0]["title"] = TITLE
    chats[0]["members"][1]["name"] = "Sam Sample"
    chats[0]["members"].append({"id": PAT, "name": "Pat Smith"})
    if case == "activity":
        chats[0]["members"][-1] = {"id": TAY, "name": "Tay Green"}
        seed_activity(syn)
    if case in ("direct", "list-leave"):
        chats.reverse()
    (syn / "chats.json").write_text(json.dumps(chats))
    save(cache, "chats.json", chats)
    response = {"status": 200}
    if case == "denied":
        response = {"status": 403}
    elif case == "partial":
        response = {"status": 207, "body": {"multipleStatus": [
            {"id": ADA, "statusCode": 200}, {"id": TAY, "statusCode": 403, "statusSubCode": 14}]}}
    (syn / "group-update.json").write_text(json.dumps(response))
    (syn / "create-thread.json").write_text(json.dumps({"status": 201, "location": THREADS + "/" + quote(GROUP, safe="")}))


def actions(case):
    events = []
    t = 1.0

    def tap(key, value=None, secondary=False):
        nonlocal t
        events.append({"t": t, "type": "click", "key": key, "wait_s": 10,
                       "button": "secondary" if secondary else "primary"})
        if value:
            events.append({"t": t + 0.19, "type": "type", "text": value})
        t += 0.9 + len(value) * 0.04 if value else 0.43

    if case == "rename":
        tap("teams-group-rename")
        tap("teams-group-name", f"  {RENAMED}  ")
    elif case in ("remove", "denied", "cancel"):
        tap("teams-group-remove-" + PAT)
    elif case == "leave":
        tap("teams-group-leave")
    elif case == "list-leave":
        tap("ib-ses_teams" + digest(CHAT), secondary=True)
        tap("popup-item-leave-chat")
    elif case != "activity":
        tap("teams-group-add")
        if case in ("direct", "existing"):
            tap("new-chat-query", "Sam")
            if case == "direct":
                tap("new-chat-person-" + SAM)
        else:
            tap("new-chat-query", "Ada")
            tap("new-chat-person-" + ADA)
            if case in ("add-all", "partial"):
                tap("new-chat-query", "Tay")
                tap("new-chat-person-" + TAY)
                tap("teams-history-all")
            if case in ("add-days", "invalid-days", "options"):
                tap("teams-history-days")
                tap("teams-history-input", "1000" if case == "invalid-days" else "7")
    if case == "cancel":
        tap("new-chat-cancel")
    elif case not in ("activity", "options", "existing"):
        tap("teams-group-submit")
    return events + [{"t": t + 0.9, "type": "mark", "name": case}]


def check_requests(case, calls, before, after):
    queries = {
        "add-all": ["Ada", "Tay"], "partial": ["Ada", "Tay"], "existing": ["Sam"], "direct": ["Sam"],
        "add-none": ["Ada"], "options": ["Ada"], "invalid-days": ["Ada"], "add-days": ["Ada"],
    }
    for term in queries.get(case, []):
        assert calls.pop(0) == {"type": "people_search", "method": "POST", "url": DIRECTORY, "body": term}
    if case in ("activity", "cancel", "invalid-days", "existing", "options"):
        assert not calls, calls
        return
    event, = calls
    if case == "direct":
        assert event == {"type": "create_chat", "method": "POST", "url": THREADS,
                         "body": {"members": [{"id": i, "role": "Admin"} for i in (ME, ADA, SAM)],
                                  "properties": {"threadType": "chat", "chatFilesIndexId": 2}}}, event
    elif case in ("leave", "list-leave", "remove", "denied"):
        who = ME if "leave" in case else PAT
        assert event == {"type": "group_update", "method": "DELETE", "headers": HEADERS,
                         "url": THREAD + "/members/" + who}, event
    else:
        if case == "rename":
            path, body = "/properties?name=topic", {"topic": RENAMED}
        else:
            path = "/members"
            people = [ADA, TAY] if case in ("add-all", "partial") else [ADA]
            history = -1 if case == "add-none" else 0
            if case == "add-days":
                history = event["body"]["members"][0]["shareHistoryTime"]
                assert before <= history + 604800000 <= after, (before, history, after)
            assert type(event["body"]["members"][0]["shareHistoryTime"]) is int
            body = {"members": [{"id": i, "role": "Admin", "shareHistoryTime": history} for i in people]}
        assert event == {"type": "group_update", "method": "PUT", "url": THREAD + path,
                         "headers": {**HEADERS, "content-type": "application/json"}, "body": body}, event


def run(case):
    with tempfile.TemporaryDirectory() as td:
        syn, cache = pathlib.Path(td) / "server", pathlib.Path(td) / "cache"
        prepare(syn, cache, case)
        outbound = OUT / f"{case}.jsonl"
        outbound.write_text("")
        before = time.time_ns() // 1000000
        tree = harness.run_case(case, actions(case), syn, cache, outbound)
        after = time.time_ns() // 1000000
        calls = [json.loads(line) for line in outbound.read_text().splitlines()]
        check_requests(case, [e for e in calls if e["type"] not in ("reaction_window", "chat_settings")], before, after)
        keys, text = keys_of(tree), all_text(tree)
        chats = {c["id"]: c for c in json.loads((cache / "chats.json").read_text())["payload"]}
        members = {m["id"] for m in chats.get(CHAT, {}).get("members", [])}
        assert "teams-group-remove-" + ME not in keys
        if case == "rename":
            assert chats[CHAT]["title"] == RENAMED and RENAMED in text and "Group renamed" in text, text
        elif case.startswith("add-"):
            assert ADA in members and "teams-person-Ada Example" in keys and "People added" in text, text
            assert ("teams-person-Tay Green" in keys) == (case == "add-all")
        elif case in ("remove", "cancel", "denied"):
            assert (PAT in members) == (case != "remove") == ("teams-person-Pat Smith" in keys), text
            if case == "denied":
                assert "Teams could not update this chat." in text and "Person removed" not in text
            else:
                assert "new-chat-card" not in keys
        elif "leave" in case:
            assert CHAT not in chats and "ib-ses_teams" + digest(CHAT) not in keys, text
            assert "You left the chat" in text and "Existing direct history" in text and "teams-group-leave" not in keys, text
        elif case == "direct":
            assert {p["id"] for p in chats[GROUP]["members"]} == {ME, ADA, SAM}
            assert {p["id"] for p in chats[EXISTING]["members"]} == {ME, ADA}
            assert "Ada Example, Sam Sample" in text and "Existing direct history" not in [
                e.get("text") for e in tree["elements"] if 300 < e["rect"][0] < 1050]
        elif case == "activity":
            lines = [e["text"] for e in tree["elements"] if (e.get("key") or "").startswith("teams-activity-")]
            assert lines == ["Sam Sample renamed the group to Plan & ship.", "Sam Sample added Pat Smith, Tay Green to the chat.",
                             "Sam Sample removed Pat Smith from the chat.", "Tay Green left the chat.", "You added Tay Green to the chat."], lines
            assert "Ordinary chat message" in text and sum(k.startswith("teams-menu-msg_") for k in keys) == 1
        elif case == "existing":
            assert "new-chat-person-" + SAM not in keys and "No people found" in text
        elif case == "partial":
            assert "Teams could not confirm every change." in text and "People added" not in text
        else:
            assert all(label in text for label in ("View chat history", "No history", "Past days", "All history")), text
            assert "teams-history-input" in keys and ADA not in members
        print(f"PASS {case}: group chat management", flush=True)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    harness.OUT = OUT
    for case in CASES:
        run(case)
