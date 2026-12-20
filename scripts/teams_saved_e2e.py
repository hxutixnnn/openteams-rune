import hashlib
import json
import os
import pathlib
import re
import sys
import tempfile
from urllib.parse import quote

sys.dont_write_bytecode = True
import teams_reply_e2e as harness
from teams_new_chat_e2e import SAM, save, seed
from teams_search_e2e import all_text, keys_of

OUT = pathlib.Path(os.environ.get("SAVED_PROOF_OUT", "target/saved-proof"))
CHAT = "19:previous@thread.v2"
ARCHIVE = "19:archive@thread.v2"
ID = "1796893200000"
ROOT = "1796893100000"
TEXT = "Confirm the release date."
BASE = "https://teams.cloud.microsoft/api/chatsvc/v1/users/ME/conversations/"
LIST = BASE + "48%3Asaved/messages?view=msnp24Equivalent|supportsMessageProperties&pageSize=200"
AUTH = {"X-MS-Migration": "True", "X-Ms-Test-User": "False"}


def digest(value):
    return hashlib.sha256(value.encode()).hexdigest()


def key(chat):
    return "msg_teams" + digest(f"{chat}\n{ID}")[:24]


def activity(chat, version, preview, root, deleted=False):
    data = {"sourceThreadId": chat, "sourceMessageId": int(ID), "sourceReplyChainId": int(root),
            "sourceUserImDisplayName": "Sam Sample", "sourceUserId": SAM, "messagePreview": preview,
            "sourceThreadTopic": "Archive" if chat == ARCHIVE else "Old title",
            "activityTimestamp": "2026-12-11T10:00:00Z", "sourceMessageVersion": int(ID)}
    if deleted:
        data["deleteActivityTimestamp"] = "2026-12-11T10:05:00Z"
    return {"id": str(version), "version": str(version), "properties": {
        "activity": json.dumps(data) if chat == CHAT else data}}


def prepare(syn, cache, case):
    seed(syn, cache)
    file = syn / "messages" / f"{CHAT}.json"
    msg, = json.loads(file.read_text())
    msg.update(id=ID, sender_name="Sam Sample", html=f"<p>{TEXT}</p>")
    if case == "reply":
        msg["parent_message_id"] = ROOT
    file.write_text(json.dumps([msg]))
    save(cache, f"chat-{digest(CHAT)}.json", [msg])
    original = activity(CHAT, 102, TEXT, ID)
    archived = activity(ARCHIVE, 108, "Historical schedule", ROOT)
    page = {"messages": [], "_metadata": {}}
    if case in ("unsave", "unsave-error"):
        page["messages"] = [original]
    if case in ("list", "jump", "remote-unsave"):
        assert all(ARCHIVE.encode() not in p.read_bytes() for p in cache.glob("*.json"))
        page["messages"] = [archived, activity("19:removed", 106, "Removed entry", ID, deleted=True)]
        page["_metadata"] = {"backwardLink": "https://example.invalid/previous",
                             "syncState": "https://example.invalid/?syncState=token+/=&pageSize=200"}
        second = [original, archived, activity("19:removed", 101, "Stale entry", ID)]
        (syn / "saved-1.json").write_text(json.dumps({"messages": second, "_metadata": {}}))
        (syn / "search-target.json").write_text(json.dumps({
            "id": ID, "parentMessageId": ROOT, "imDisplayName": "Sam Sample", "from": {"mri": SAM},
            "originalArrivalTime": "2026-12-10T09:00:00Z", "content": "<p>Historical schedule loaded by ID</p>"}))
        (syn / "messages" / f"{ARCHIVE}.json").write_text(json.dumps([
            dict(msg, id="1796993200000", chat_id=ARCHIVE, html="<p>Newer reply</p>", arrival="2026-12-11T09:00:00Z")]))
    if case == "list-error":
        page = {"error": "unavailable"}
    (syn / "saved-0.json").write_text(json.dumps(page))
    (syn / "saved-write.json").write_text(json.dumps({"status": 403 if case.endswith("-error") else 200}))


def actions(case):
    menu = "teams-menu-" + key(CHAT)
    steps = {
        "menu": [menu],
        "save": [menu, "popup-item-save", "teams-saved"],
        "reply": [menu, "popup-item-save", menu],
        "unsave": [menu, "popup-item-unsave", "teams-saved"],
        "unsave-error": ["teams-saved", "teams-saved-remove-" + key(CHAT)],
        "save-error": [menu, "popup-item-save", menu],
        "jump": ["teams-saved", "teams-saved-open-" + key(ARCHIVE)],
        "refresh": ["teams-saved", "teams-saved-refresh"],
        "remote-unsave": ["teams-saved", "teams-saved-remove-" + key(ARCHIVE)],
    }.get(case, ["teams-saved"])
    events = [{"t": 1.0 + i * 0.65, "type": "tap", "key": k, "wait_s": 10} for i, k in enumerate(steps)]
    return events + [{"t": events[-1]["t"] + 1.1, "type": "mark", "name": case}]


def check_requests(case, records):
    calls = [e for e in records if e.get("type") not in ("chat_settings", "reaction_window")]
    headers = {**AUTH, "x-ms-request-priority": "10"}
    pages = [""] if case not in ("jump", "list", "remote-unsave") else ["", "&syncState=token%2B%2F%3D"]
    if case == "refresh":
        pages.append("")
    for token in pages:
        assert calls.pop(0) == {"type": "saved_list", "method": "GET", "url": LIST + token + "&startTime=1",
                                "headers": headers}, records
    if case == "jump":
        assert calls.pop(0) == {"type": "search_target", "method": "GET",
                                "url": "https://teams.cloud.microsoft/api/csa/synthetic/api/v1/chats/"
                                       + quote(ARCHIVE, safe="") + "/messages/" + ID}
    if case in ("save", "reply", "unsave", "save-error", "unsave-error", "remote-unsave"):
        event = calls.pop(0)
        cv = event["headers"]["ms-cv"]
        assert re.fullmatch(r"[A-Za-z0-9+/]{22}\.0", cv)
        chat = ARCHIVE if case == "remote-unsave" else CHAT
        root = ROOT if case in ("reply", "remote-unsave") else ID
        assert event == {"type": "saved_write", "method": "PUT",
                         "url": BASE + quote(chat, safe="") + "/rcmetadata/" + root,
                         "headers": {**AUTH, "content-type": "application/json", "ms-cv": cv},
                         "body": {"s": int(case in ("save", "save-error", "reply")), "mid": int(ID)}}, event
        assert type(event["body"]["s"]) is int
    assert not calls, calls


def run(case):
    with tempfile.TemporaryDirectory() as td:
        syn, cache = pathlib.Path(td) / "server", pathlib.Path(td) / "cache"
        prepare(syn, cache, case)
        outbound = OUT / f"{case}.jsonl"
        outbound.write_text("")
        tree = harness.run_case(case, actions(case), syn, cache, outbound)
        check_requests(case, [json.loads(line) for line in outbound.read_text().splitlines()])
        keys, text = keys_of(tree), all_text(tree)
        local, remote = ("teams-saved-open-" + key(chat) for chat in (CHAT, ARCHIVE))
        if case in ("menu", "save-error"):
            assert "Save this message" in text and "popup-item-unsave" not in keys, text
            if case == "save-error":
                assert "Could not save this message." in text and "Message saved" not in text
        elif case == "reply":
            assert "Unsave this message" in text and "popup-item-save" not in keys, text
        elif case == "save":
            assert local in keys and "Sam Sample · Old group" in text and text.count(TEXT) >= 2, text
            assert "Message saved" in text
        elif case in ("unsave", "refresh"):
            assert "No saved messages yet" in text and local not in keys, text
        elif case == "unsave-error":
            assert "Could not unsave this message." in text and local in keys, text
        elif case == "list":
            rows = [e["key"] for e in tree["elements"] if (e.get("key") or "").startswith("teams-saved-open-")]
            assert rows == [remote, local], rows
            assert "Sam Sample · Archive" in text and "Sam Sample · Old group" in text
            assert "Historical schedule" in text and "Removed entry" not in text and "Stale entry" not in text
        elif case == "remote-unsave":
            assert remote not in keys and local in keys and "Historical schedule" not in text, text
        elif case == "jump":
            assert "teams-saved-dialog" not in keys and "Archive" in text and "Historical schedule loaded by ID" in text, text
            marker, = [e for e in tree["elements"] if e.get("key") == "teams-search-highlight-" + key(ARCHIVE)]
            assert marker["text"] == "Saved", marker
            assert 0 < marker["rect"][1] < 880 and marker["rect"][0] < 1100, marker
            rows = json.loads((cache / f"chat-{digest(ARCHIVE)}.json").read_text())["payload"]
            assert sum(row["id"] == ID for row in rows) == 1
        elif case == "list-error":
            assert "Could not load saved messages." in text and "No saved messages yet" not in text
        print(f"PASS {case}: saved messages", flush=True)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    harness.OUT = OUT
    for case in ("menu", "save", "reply", "unsave", "list", "remote-unsave", "jump", "list-error", "save-error", "unsave-error", "refresh"):
        run(case)
