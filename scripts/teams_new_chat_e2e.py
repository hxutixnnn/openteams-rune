import hashlib
import json
import os
import pathlib
import subprocess
import tempfile
import urllib.parse

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("NEW_CHAT_PROOF_OUT", "target/new-chat-proof"))
ME = "8:orgid:synthetic-account"
ADA = "8:orgid:00000000-0000-0000-0000-000000000011"
SAM = "8:orgid:00000000-0000-0000-0000-000000000022"
TAY = "8:orgid:00000000-0000-0000-0000-000000000033"
EXISTING = "19:ada_me@unq.gbl.spaces"
DIRECT = "19:me_sam@unq.gbl.spaces"
GROUP = "19:project@thread.v2"
SEARCH = "https://teams.cloud.microsoft/api/mt/synthetic/beta/users/searchV2?includeDLs=true&enableGuest=true&includeBots=true&includeEDUsers=true&skypeTeamsInfo=true&source=newChat"
THREADS = "https://teams.cloud.microsoft/api/chatsvc/v1/threads"


def seed(syn, cache):
    (syn / "messages").mkdir(parents=True)
    cache.mkdir()
    people = [
        {"mri": ADA, "displayName": "Ada Example", "email": "ada@example.test"},
        {"mri": SAM, "displayName": "Sam Sample", "email": "sam@example.test"},
        {"objectId": TAY.removeprefix("8:orgid:"), "displayName": "Tay Green", "userPrincipalName": "tay@example.test"},
        {"mri": SAM, "displayName": "Sam Duplicate"},
        {"mri": "28:00000000-0000-0000-0000-000000000044", "displayName": "Sam Bot"},
    ]
    (syn / "people.json").write_text(json.dumps({"value": people}))
    chats = []
    for cid, title, mri, content in [
        ("19:previous@thread.v2", "Old group", SAM, "Previous group history"),
        (EXISTING, "Ada Example", ADA, "Existing direct history"),
    ]:
        ts = "2026-12-10T09:00:00Z"
        chats.append({
            "id": cid, "title": title, "preview": content, "ts": ts, "unread": False,
            "folder_id": None, "thread_type": "chat",
            "members": [{"id": ME, "name": "Synthetic User"}, {"id": mri, "name": title}],
        })
        messages = [{
            "id": "m1", "chat_id": cid, "sender_name": title, "sender_id": mri,
            "arrival": ts, "html": f"<p>{content}</p>", "client_message_id": None,
            "reactions": [], "links": [], "properties": None,
        }]
        (syn / "messages" / f"{cid}.json").write_text(json.dumps(messages))
        save(cache, "chat-" + hashlib.sha256(cid.encode()).hexdigest() + ".json", messages)
    for name, payload in [("chats.json", chats), ("folders.json", [])]:
        (syn / name).write_text(json.dumps(payload))
        save(cache, name, payload)


def save(cache, name, payload):
    envelope = {"version": 1, "accountID": "synthetic-account", "tenantID": "synthetic-tenant", "payload": payload}
    (cache / name).write_text(json.dumps(envelope))


def run_case(name, choices, message="", thread=None, status=201, cancel=False):
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache = root / "syn", root / "cache"
        seed(syn, cache)
        if thread:
            location = THREADS + "/" + urllib.parse.quote(thread, safe="")
            (syn / "create-thread.json").write_text(json.dumps({"status": status, "location": location}))
        actions = []

        def action(t, key):
            actions.append({"t": t, "type": "click" if key in ("new-chat-query", "new-chat-message") else "tap", "key": key, "wait_s": 10})

        action(1.0, "new")
        t = 1.4
        for query, person in choices:
            if query:
                action(t, "new-chat-query")
                actions.append({"t": t + 0.25, "type": "type", "text": query})
                action(t + 1.1, f"new-chat-person-{person}")
                t += 1.5
            else:
                action(t, f"new-chat-remove-{person}")
                t += 0.4
        if message:
            action(t, "new-chat-message")
            actions.append({"t": t + 0.25, "type": "type", "text": message})
            t += 0.7
        action(t, "new-chat-cancel" if cancel else "new-chat-submit")
        actions.append({"t": t + 1.7, "type": "mark", "name": name})
        script = root / "actions.json"
        script.write_text(json.dumps(actions))
        home, dirs, outbound = root / "home", root / "dirs", root / "outbound.jsonl"
        home.mkdir()
        dirs.mkdir()
        env = dict(os.environ, HOME=str(home), RUNE_DIRS_ROOT=str(dirs),
                   OPENTEAMS_RUNE_CACHE_DIR=str(cache), OPENTEAMS_RUNE_SYNTHETIC_TEAMS=str(syn),
                   OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND=str(outbound), OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS="50")
        tree = OUT / f"{name}.tree.json"
        result = subprocess.run(
            [BIN, "--teams", "--no-local-server", "--scene", "session", "--settle", "--realtime",
             "--size", "1440x900", "--scale", "1", "--script", str(script),
             "--snap", str(OUT / f"{name}.png"), "--tree", str(tree)],
            env=env, text=True, capture_output=True, timeout=90,
        )
        (OUT / f"{name}.stdout.log").write_text(result.stdout)
        (OUT / f"{name}.stderr.log").write_text(result.stderr)
        assert result.returncode == 0, (name, result.returncode, result.stderr[-600:])
        elements = json.loads(tree.read_text())["elements"]
        events = [json.loads(line) for line in outbound.read_text().splitlines() if line.strip()]
        events = [e for e in events if e.get("type") not in ("chat_settings", "reaction_window")]
        (OUT / f"{name}.outbound.json").write_text(json.dumps(events, indent=2))
        expected = [{"type": "people_search", "method": "POST", "url": SEARCH, "body": q} for q, _ in choices if q]
        assert events[:len(expected)] == expected, (name, events)
        chats = json.loads((cache / "chats.json").read_text())["payload"]
        return elements, events[len(expected):], chats


def assert_created(name, choices, recipients, thread, message):
    elements, events, chats = run_case(name, choices, message, thread)
    props = {"threadType": "chat", "chatFilesIndexId": 2}
    if len(recipients) == 1:
        props.update(fixedRoster=True, uniquerosterthread=True)
    members = [{"id": mri, "role": "Admin"} for mri in [ME, *recipients]]
    assert len(events) == 2, events
    assert events[0] == {"type": "create_chat", "method": "POST", "url": THREADS,
                         "body": {"members": members, "properties": props}}, events[0]
    client_id = events[1]["clientmessageid"]
    assert client_id.isdigit() and len(client_id) == 19, client_id
    assert events[1] == {"chat": thread, "text": message, "messageType": "Text", "content": message,
                         "replyTo": None, "mentions": [], "clientmessageid": client_id}, events[1]
    assert [chat["id"] for chat in chats].count(thread) == 1, chats
    assert any(e.get("key") == "teams-outgoing" for e in elements)
    assert any(e.get("text") == message for e in elements)
    assert not any(e.get("key") == "new-chat-card" for e in elements)
    print(f"PASS {name} creates the requested roster and sends the first message to the returned thread")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    elements, events, chats = run_case("existing", [("Ada", ADA)])
    assert not events and len(chats) == 2, (events, chats)
    assert any(e.get("text") == "Existing direct history" for e in elements)
    assert not any(e.get("key") == "new-chat-card" for e in elements)
    print("PASS an existing 1:1 opens with history and no create or send")
    assert_created("direct", [("Sam", SAM)], [SAM], DIRECT, "Hello Sam")
    assert_created("group", [("Ada", ADA), ("Sam", SAM), ("", ADA), ("tay@", TAY)], [SAM, TAY], GROUP, "Hello group")
    elements, events, chats = run_case("cancel", [("Sam", SAM)], "Not sent", cancel=True)
    assert not events and len(chats) == 2 and not any(e.get("key") == "new-chat-card" for e in elements)
    print("PASS cancelling does not create or send")
    elements, events, chats = run_case("partial", [("Sam", SAM), ("Tay", TAY)], "Private", GROUP, 207)
    assert [e.get("type") for e in events] == ["create_chat"] and len(chats) == 2, events
    assert any("Your message was not sent" in (e.get("text") or "") for e in elements)
    print("PASS unconfirmed membership keeps the first message out of the chat")


if __name__ == "__main__":
    main()
