import hashlib
import json
import threading
import time

from teams_realtime_e2e import CONNECT, store

CHAT = "chat-pin-1"
ALPHA = "chat-ctrl-1"
BETA = "chat-ctrl-2"
BASE = "https://teams.cloud.microsoft/api/chatsvc/v1/"
FOLDERS = ("https://teams.cloud.microsoft/api/csa/synthetic/api/v1/teams/users/me/conversationFolders"
           "?supportsAdditionalSystemGeneratedFolders=true&supportsSliceItems=true")
ALERTS = BASE + "users/ME/conversations?view=msnp24Equivalent&pageSize=200&startTime=1&targetType=All"
OTHER = {"itemId": "other", "itemType": "Message", "preserve": 42}
ITEM = {"itemId": "m1", "itemType": "Message"}


def sid(chat):
    return "ses_teams" + hashlib.sha256(chat.encode()).hexdigest()[:24]


def result(syn, name, body=None, status=200):
    store(syn / (name + ".json"), {"status": status, "body": body})


def thread(syn, name, pins):
    result(syn, name, {"id": CHAT, "properties": {"pinnedItems": json.dumps(pins)}})


def favorites(syn, ids, name="favorites", version=13):
    result(syn, name, {"folderHierarchyVersion": version, "conversationFolders": [
        {"id": "archive", "folderType": "UserCreated", "conversationFolderItems": []},
        {"id": "fav", "folderType": "Favorites",
         "conversationFolderItems": [{"conversationId": cid, "itemType": "Conversation"} for cid in ids]}]})


def alerts(syn, ids):
    result(syn, "alerts-0", {"conversations": [{"id": cid, "properties": {"alerts": "false"}} for cid in ids]})


def calls(wire, kind):
    return [row for line in wire.read_text().splitlines(keepends=True)
            if line.endswith("\n") and (row := json.loads(line))["type"] == kind]


def push(syn, wire, path, payload, prepare):
    frames = syn / "realtime.frames"
    frames.write_text("1::\n" + CONNECT + "\n2::\n")

    def dispatch():
        for _ in range(200):
            if calls(wire, "trouter_register") and calls(wire, "reaction_window") and calls(wire, "chat_settings"):
                break
            time.sleep(.02)
        time.sleep(.55)
        prepare()
        request = {"id": 1, "method": "POST", "url": "/v4/u/fixture/" + path,
                   "headers": {"trouter-request": "req-1"}, "body": json.dumps(payload)}
        with frames.open("a") as f:
            f.write("3:::" + json.dumps(request) + "\n")

    worker = threading.Thread(target=dispatch, daemon=True)
    worker.start()
    return worker


def acknowledged(wire):
    replies = [json.loads(e["frame"][4:]) for e in calls(wire, "trouter_frame") if e["frame"].startswith("3:::")]
    assert len(replies) == 1 and replies[0]["status"] == 200, replies
