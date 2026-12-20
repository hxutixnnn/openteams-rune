import datetime
import hashlib
import json
import os
import pathlib
import sys
import tempfile
import urllib.parse

sys.dont_write_bytecode = True
import teams_reply_e2e as harness
from teams_new_chat_e2e import ADA, EXISTING, GROUP, ME, SAM, SEARCH, TAY, THREADS, save, seed
from teams_search_e2e import all_text, keys_of

OUT = pathlib.Path(os.environ.get("FORWARD_PROOF_OUT", "target/forward-proof"))
SOURCE = "19:previous@thread.v2"
OTHER = "19:release@thread.v2"
MESSAGE = "1796893200000"
ORIGINAL = "Release notes are ready."
NOTE = "Review <today> & confirm"
NOTE_HTML = "<p>Review &lt;today&gt; &amp; confirm</p>"
DIRECTORY = SEARCH.replace("skypeTeamsInfo=true&source=newChat", "includeChats=true&skypeTeamsInfo=true&source=forwardMessage")
FORWARD = THREADS.removesuffix("threads") + "users/ME/conversations/19%3Aprevious%40thread.v2/messages/forward"


def digest(value):
    return hashlib.sha256(value.encode()).hexdigest()


def prepare(syn, cache, name):
    seed(syn, cache)
    chats = json.loads((syn / "chats.json").read_text())
    chats[0].update(title="Planning", preview=ORIGINAL)
    chats[0]["members"][1]["name"] = "Sam Sample"
    chats.append(dict(chats[0], id=OTHER, title="Release team", preview="Weekly update"))
    chat = SOURCE
    msg, = json.loads((syn / "messages" / f"{SOURCE}.json").read_text())
    msg.update(id=MESSAGE, sender_name="Sam Sample", html=f"<p>{ORIGINAL}</p>")
    if name == "received":
        chat = EXISTING
        chats[0], chats[1] = chats[1], chats[0]
        context = {"originalSender": SAM, "originalSentTime": msg["arrival"], "messageId": MESSAGE,
                   "originalThreadId": SOURCE, "messageType": "RichText/Html"}
        msg.update(chat_id=chat, sender_name="Ada Example", sender_id=ADA, id="1796893260000",
                   html=NOTE_HTML + f'<blockquote itemtype="http://schema.skype.com/Forward"><p>{ORIGINAL}</p></blockquote>',
                   properties=json.dumps({"originalMessageContext": json.dumps(context), "forwardTemplateId": "basic_forward_message_template"}))
        chats[0]["preview"] = "New message"
    (syn / "messages" / f"{chat}.json").write_text(json.dumps([msg]))
    save(cache, f"chat-{digest(chat)}.json", [msg])
    (syn / "chats.json").write_text(json.dumps(chats))
    save(cache, "chats.json", chats)
    (syn / "create-thread.json").write_text(json.dumps({"status": 201, "location": THREADS + "/" + urllib.parse.quote(GROUP, safe="")}))
    for target in [EXISTING, OTHER, GROUP]:
        result = {"statusCode": 201, "threadId": target, "messageId": "1796893260000"}
        if name == "partial" and target == OTHER:
            result.update(statusCode=403, error={"code": "ForwardNotAllowed"})
        (syn / f"forward-{digest(target)}.json").write_text(json.dumps([result]))


def actions(name):
    steps = []
    t = 1.0

    def tap(key, value=None):
        nonlocal t
        steps.append({"t": t, "type": "click" if value else "tap", "key": key, "wait_s": 10})
        if value:
            steps.append({"t": t + 0.22, "type": "type", "text": value})
        t += 1.0 + 0.035 * len(value) if value else 0.45

    if name != "received":
        tap("teams-menu-msg_teams" + digest(f"{SOURCE}\n{MESSAGE}")[:24])
        tap("popup-item-forward")
        if name in ("direct", "group"):
            tap("new-chat-query", "Ada")
            tap(f"new-chat-person-{ADA}")
            if name == "group":
                tap("new-chat-query", "Tay")
                tap(f"new-chat-person-{TAY}")
        else:
            tap("teams-forward-chat-" + EXISTING)
            tap("teams-forward-chat-" + OTHER)
        if name != "direct":
            tap("teams-forward-note", NOTE)
        if name == "cancel":
            tap("teams-forward-remove-" + EXISTING)
            tap("new-chat-cancel")
        elif name != "preview":
            tap("teams-forward-submit")
            if name == "partial":
                t += 0.5
                tap("teams-forward-submit")
    steps.append({"t": t + 0.7, "type": "mark", "name": name})
    return steps


def check_outbound(name, events):
    if name in ("preview", "cancel", "received"):
        assert not events, events
        return
    if name in ("direct", "group"):
        assert events.pop(0) == {"type": "people_search", "method": "POST", "url": DIRECTORY, "body": "Ada"}
    if name == "group":
        assert events.pop(0) == {"type": "people_search", "method": "POST", "url": DIRECTORY, "body": "Tay"}
        assert events.pop(0) == {"type": "create_chat", "method": "POST", "url": THREADS, "body": {
            "members": [{"id": mri, "role": "Admin"} for mri in [ME, ADA, TAY]],
            "properties": {"threadType": "chat", "chatFilesIndexId": 2}}}
    destinations = {"direct": [EXISTING], "group": [GROUP], "chats": [EXISTING, OTHER], "partial": [EXISTING, OTHER, OTHER]}
    assert len(events) == len(destinations[name]), events
    ids = {}
    for event, target in zip(events, destinations[name]):
        assert event["method"] == "POST" and event["url"] == FORWARD and event["type"] == "forward_message"
        request_id = event["headers"]["x-ms-client-request-id"]
        assert request_id and event["headers"] == {
            "content-type": "application/json", "x-ms-request-priority": "0", "X-MS-Migration": "True",
            "X-Ms-Test-User": "False", "x-ms-client-request-id": request_id}
        extra = event["body"]["additionalMessage"]
        cid, stamp = extra["clientmessageid"], extra["composetime"]
        assert len(cid) == 19 and cid.isdigit() and ids.setdefault(target, cid) == cid
        assert datetime.datetime.fromisoformat(stamp.replace("Z", "+00:00")).tzinfo
        assert event["body"] == {"messageIds": [MESSAGE], "targetThreadIds": [target],
                                 "templateId": "basic_forward_message_template", "additionalMessage": {
            "id": "-1", "type": "Message", "conversationid": target, "conversationLink": "blah/" + target,
            "from": ME, "fromUserId": ME, "composetime": stamp, "originalarrivaltime": stamp,
            "content": "" if name == "direct" else NOTE_HTML, "messagetype": "RichText/Html", "contenttype": "Text",
            "imdisplayname": "Synthetic User", "clientmessageid": cid, "callId": "", "state": 0,
            "version": "0", "amsreferences": [], "properties": {
                "importance": "", "links": "[]", "mentions": "[]", "onbehalfof": None, "files": "[]", "formatVariant": "TEAMS"}}}, event
    assert len(set(ids.values())) == len(ids)


def run(name):
    with tempfile.TemporaryDirectory() as td:
        syn, cache = pathlib.Path(td) / "server", pathlib.Path(td) / "cache"
        outbound = OUT / f"{name}.jsonl"
        outbound.write_text("")
        prepare(syn, cache, name)
        tree = harness.run_case(name, actions(name), syn, cache, outbound)
        records = [json.loads(line) for line in outbound.read_text().splitlines()]
        check_outbound(name, [e for e in records if e.get("type") not in ("reaction_window", "chat_settings")])
        keys, text = keys_of(tree), all_text(tree)
        assert ("Message forwarded" in text) == (name in ("direct", "group", "chats")), text
        assert ("teams-forward-submit" in keys) == (name in ("preview", "partial")), keys
        if name == "received":
            mid = digest(f"{EXISTING}\n1796893260000")[:24]
            assert f"teams-forwarded-msg_teams{mid}" in keys and "Forwarded · Sam Sample · Planning" in text, text
            body = [(e.get("text") or "").replace("\u2066", "").replace("\u2069", "")
                    for e in tree["elements"] if 248 < e["rect"][0] < 1050]
            assert any(ORIGINAL in line for line in body) and any(NOTE in line for line in body), body
        elif name in ("preview", "partial"):
            assert "Sam Sample · Planning" in text and "teams-forward-original" in keys
            assert "teams-forward-remove-" + OTHER in keys and NOTE in text
            assert ("teams-forward-remove-" + EXISTING in keys) == (name == "preview")
            if name == "partial":
                assert "Teams could not forward this message." in text
        else:
            assert ORIGINAL in text and "new-chat-card" not in keys
        print(f"PASS {name}: forward message", flush=True)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    harness.OUT = OUT
    for case in ("preview", "chats", "direct", "group", "partial", "cancel", "received"):
        run(case)
