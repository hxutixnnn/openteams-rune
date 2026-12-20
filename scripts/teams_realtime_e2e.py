import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import time
import urllib.parse
import uuid

sys.dont_write_bytecode = True
from teams_lanes_e2e import BIN, CHAT, seed

OUT = pathlib.Path(os.environ.get("REALTIME_PROOF_OUT", "target/realtime-proof"))
DIGEST = hashlib.sha256(CHAT.encode()).hexdigest()
PREVIEW = "teams-preview-ses_teams" + DIGEST[:24]
SURL = "https://example.trouter.teams.microsoft.com/v4/u/fixture/"
REGISTRAR = "https://teams.microsoft.com/registrar/prod/v3/registrations"
CONNECT = '5:::{"name":"trouter.connected","args":[{"surl":"' + SURL + '","ttl":"500","connectparams":{}}]}'
PUSH = "Arrived via push"
MISSED = "Delivered while disconnected"
RESUMED = "Arrived after reconnect"
EDIT = "Corrected by Sam"


def store(path, value):
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(value))
    tmp.replace(path)


def run(name):
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        home, dirs, cache, syn = (root / directory for directory in ("home", "dirs", "cache", "server"))
        for directory in (home, dirs, cache):
            directory.mkdir()
        seed(syn, cache)
        chats = syn / "chats.json"
        messages = syn / "messages" / f"{CHAT}.json"
        rows = json.loads(messages.read_text())
        if name == "typing-read":
            rows[0].update(sender_id="8:orgid:synthetic-account", sender_name="Synthetic User")
            store(messages, rows)
        chat = json.loads(chats.read_text())[0]
        frames = syn / "realtime.frames"
        frames.touch()
        wire = OUT / f"{name}.outbound.jsonl"
        wire.write_text("")
        tree = OUT / f"{name}.tree.json"
        script = root / "actions.json"
        duration = {"push": 2.5, "typing-read": 3.0, "changes": 5.0, "deleted": 3.0, "fallback": 38.0}[name]
        store(script, [{"t": duration, "type": "mark", "name": name}])
        env = dict(os.environ, HOME=str(home), RUNE_DIRS_ROOT=str(dirs), OPENTEAMS_RUNE_CACHE_DIR=str(cache),
                   OPENTEAMS_RUNE_SYNTHETIC_TEAMS=str(syn), OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND=str(wire),
                   OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS="35")
        args = [BIN, "--teams", "--no-local-server", "--scene", "session", "--settle", "--realtime",
                "--size", "1440x900", "--scale", "1", "--script", str(script),
                "--snap", str(OUT / f"{name}.png"), "--tree", str(tree)]
        with (OUT / f"{name}.log").open("w") as log:
            app = subprocess.Popen(args, env=env, stdout=log, stderr=log)

        def records(kind):
            lines = wire.read_text().splitlines(keepends=True)
            return [event for line in lines if line.endswith("\n") and (event := json.loads(line))["type"] == kind]

        def wait(predicate, reason, timeout=3):
            started = time.monotonic()
            while not predicate():
                assert app.poll() is None and time.monotonic() - started < timeout, (name, reason, wire.read_text()[-1200:])
                time.sleep(0.015)

        def send(*lines):
            with frames.open("a") as stream:
                stream.write("\n".join(lines) + "\n")

        def register(count):
            wait(lambda: len(records("trouter_connect")) >= count, "no connection")
            url = urllib.parse.urlsplit(records("trouter_connect")[-1]["url"])
            assert (url.scheme, url.netloc, url.path) == ("wss", "go.trouter.teams.microsoft.com", "/v4/c"), url
            query = urllib.parse.parse_qs(url.query, keep_blank_values=True)
            endpoint = query["epid"][0]
            assert uuid.UUID(endpoint).version == 4 and query["timeout"] == ["40"]
            assert json.loads(query["tc"][0]) == {"ua": "TeamsCDL", "v": "1415/26113008715", "cv": "2026.47.01.1", "hr": ""}
            send("1::", CONNECT, "2::")
            wait(lambda: sum(e["frame"] == "2::" for e in records("trouter_frame")) == count, "no heartbeat after registration")
            grant = records("trouter_register")[-1]
            assert grant == {"type": "trouter_register", "method": "POST", "url": REGISTRAR, "body": {
                "registrationId": endpoint, "nodeId": "", "transports": {"TROUTER": [{"context": "", "path": SURL, "ttl": 500}]},
                "clientDescription": {"appId": "TeamsCDLWebWorker", "aesKey": "", "languageId": "en-US",
                                      "platform": "safari", "templateKey": "TeamsCDLWebWorker_2.7", "platformUIVersion": "1415/26113008715"},
            }}, grant
            sent = [e["frame"] for e in records("trouter_frame")]
            assert sent.count("2::") == count
            assert json.loads(sent[-2][4:]) == {"name": "user.authenticate", "args": [{"headers": {
                "Authorization": "Bearer <synthetic>", "X-MS-Migration": "True", "X-Ms-Test-User": "False"}}]}
            return endpoint

        def notify(seq, kind="NewMessage", message_type="RichText/Html", content="", message_id="m2"):
            resource = {"conversationLink": f"https://notifications.skype.net/v1/users/ME/conversations/{CHAT}",
                        "id": message_id, "messagetype": message_type, "content": content, "imdisplayname": "Sam Sample",
                        "from": "https://notifications.skype.net/v1/users/ME/contacts/8:orgid:sam-1"}
            body = {"resourceType": kind, "resource": resource}
            request = {"id": seq, "method": "POST", "url": "/v4/u/fixture/messaging",
                       "headers": {"trouter-request": f"req-{seq}"}, "body": json.dumps(body)}
            send("3:::" + json.dumps(request))
            wait(lambda: any(e["frame"].startswith("5:") and '"ping"' in e["frame"] for e in records("trouter_frame")), "no ping")
            wait(lambda: len([e for e in records("trouter_frame") if e["frame"].startswith("3:::")]) >= seq, "no response")
            replies = [json.loads(e["frame"][4:]) for e in records("trouter_frame") if e["frame"].startswith("3:::")]
            assert (replies[-1]["id"], replies[-1]["status"], replies[-1]["headers"]["trouter-request"]) == (seq, 200, f"req-{seq}")
            ping = [e["frame"] for e in records("trouter_frame") if '"ping"' in e["frame"]][-1]
            send("6:::" + ping.split(":")[1].rstrip("+"))

        def publish(label, new=True):
            if new:
                num = len(rows) + 1
                rows.append(dict(rows[0], id=f"m{num}", arrival=f"2026-12-13T09:0{num}:00Z"))
            rows[-1]["html"] = f"<p>{label}</p>"
            chat.update(last_id=rows[-1]["id"], preview=label, ts=rows[-1]["arrival"])
            store(messages, rows)
            store(chats, [chat])

        def history():
            return json.loads((cache / f"chat-{DIGEST}.json").read_text())["payload"]

        try:
            wait(lambda: records("reaction_window"), "initial fetch", 15)
            endpoint = register(1)
            wait(lambda: len(records("reaction_window")) >= 2, "connected reconciliation")
            if name == "typing-read":
                notify(1, message_type="Control/Typing")
                notify(2, message_type="ThreadActivity/MemberConsumptionHorizonUpdate",
                       content=json.dumps({"user": "8:orgid:sam-1", "consumptionhorizon": "2026-12-13T09:01:00Z"}))
            elif name == "deleted":
                store(messages, [])
                notify(1, "MessageUpdate", message_id="m1")
                wait(lambda: not history(), "the final deleted row is still cached")
                chat.update(last_id="", preview="")
                store(chats, [chat])
                send('5:::{"name":"trouter.message_loss","args":[{"droppedIndicators":["messaging"]}]}')
                wait(lambda: json.loads((cache / "chats.json").read_text())["payload"][0]["preview"] == "", "no loss recovery")
            else:
                publish(PUSH)
                time.sleep(0.2)
                assert len(history()) == 1, "a timer fetched the new row without a push"
                notify(1, content=rows[-1]["html"])
                wait(lambda: len(history()) == 2 and json.loads((cache / "chats.json").read_text())["payload"][0]["preview"] == PUSH,
                     "message or sidebar did not arrive", 2)
                if name == "changes":
                    publish(EDIT, new=False)
                    notify(2, "MessageUpdate", content=rows[-1]["html"])
                    wait(lambda: history()[-1]["html"] == rows[-1]["html"], "edit not delivered")
                    rows[-1]["reactions"] = [{"key": "like", "count": 1}]
                    store(messages, rows)
                    notify(3, "PartialMessageUpdate")
                    wait(lambda: history()[-1]["reactions"], "reaction missing")
                    rows[0]["properties"] = json.dumps({"deletetime": "1797152580000"})
                    store(messages, rows)
                    notify(4, "MessageUpdate", message_id="m1")
                    wait(lambda: history()[0]["properties"] == rows[0]["properties"], "deleted row still present")
                if name == "fallback":
                    send("0::")
                    wait(lambda: len(records("trouter_connect")) >= 2, "no reconnect attempt", 5)
                    publish(MISSED)
                    time.sleep(0.35)
                    assert len(history()) == 2, "message arrived before the fallback poll"
                    wait(lambda: len(history()) == 3, "normal 30s poll did not catch up", 33)
                    assert history()[-1]["html"] == rows[-1]["html"] and len(records("trouter_register")) == 1
                    previous = len(records("reaction_window"))
                    assert register(2) == endpoint
                    wait(lambda: len(records("reaction_window")) > previous, "no reconnect reconciliation")
                    publish(RESUMED)
                    notify(2, content=rows[-1]["html"], message_id="m4")
                    notify(3, content=rows[-1]["html"], message_id="m4")
                    wait(lambda: len(history()) == 4, "no post-reconnect push", 2)
            assert app.wait(timeout=50) == 0, name
        finally:
            if app.poll() is None:
                app.kill()
                app.wait()
        elements = json.loads(tree.read_text())["elements"]
        labels = [e.get("text") or e.get("label") for e in elements if e.get("key") != PREVIEW]
        previews = [e.get("text") or e.get("label") for e in elements if e.get("key") == PREVIEW]
        if name == "deleted":
            assert not previews and "Ready when you are" not in labels and not history(), (previews, labels)
            print("PASS deletion of final message and loss recovery without stale preview", flush=True)
            return
        activity = [e.get("text") for e in elements if (e.get("key") or "").startswith("teams-activity-")]
        expected = {"push": PUSH, "fallback": RESUMED, "changes": EDIT, "typing-read": "Sam Sample is typing..."}[name]
        assert previews == [expected] and labels.count(expected) == 1, (name, previews, labels)
        if name == "fallback":
            assert labels.count(PUSH) == labels.count(MISSED) == 1 and [r["id"] for r in history()] == ["m1", "m2", "m3", "m4"]
        if name == "typing-read":
            assert labels.count("Seen") == 2 and "Sent" not in labels and activity == ["Seen"]
        if name == "changes":
            assert PUSH not in labels and "Ready when you are" not in labels and activity == ["Reacted"]
            assert "This message has been deleted" in labels
            assert any((e.get("key") or "").startswith("teams-pill-") for e in elements)
        print(f"PASS {name}: {expected} in the open chat and sidebar", flush=True)


if __name__ == "__main__":
    OUT.mkdir(exist_ok=True, parents=True)
    for case in ("push", "typing-read", "changes", "deleted", "fallback"):
        run(case)
