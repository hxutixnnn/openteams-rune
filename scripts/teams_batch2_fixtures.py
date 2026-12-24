import hashlib
import json
import os
import pathlib
import subprocess
import tempfile
import time

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"
SAM = "8:orgid:00000000-0000-0000-0000-0000000000c1"
ADA = "8:orgid:00000000-0000-0000-0000-00000000000a"


def sid(chat_id):
    return "ses_teams" + hashlib.sha256(chat_id.encode()).hexdigest()[:24]


def mid(chat_id, message_id):
    return "msg_teams" + hashlib.sha256(f"{chat_id}\n{message_id}".encode()).hexdigest()[:24]


def envelope(payload):
    return {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}


def message(chat_id, message_id, sender_id, sender_name, html, arrival="2026-12-13T09:00:00Z", **extra):
    base = {
        "id": message_id,
        "chat_id": chat_id,
        "sender_name": sender_name,
        "sender_id": sender_id,
        "html": html,
        "arrival": arrival,
        "client_message_id": None,
        "reactions": [],
        "links": [],
        "mentions_me": False,
        "mentions": [],
        "reply_to": None,
        "attachments": [],
        "pinned": False,
        "delivery": "",
        "compose_time": arrival,
        "properties": None,
    }
    base.update(extra)
    return base


def chat(chat_id, title, members=None, unread=0, muted=False, pinned=False, thread_type="chat", last=None, **extra):
    members = members or [{"id": ACCOUNT, "name": "Synthetic User"}, {"id": SAM, "name": "Sam Sample"}]
    out = {
        "id": chat_id,
        "title": title,
        "preview": "Ready when you are",
        "unread": unread > 0,
        "unread_count": unread,
        "ts": "2026-12-13T09:00:00Z",
        "folder_id": None,
        "members": members,
        "muted": muted,
        "pinned": pinned,
        "thread_type": thread_type,
        "team_name": "",
        "last_id": last or "m1",
        "last_sender": members[-1]["name"],
    }
    out.update(extra)
    return out


def seed(syn, cache, chats, messages):
    syn.mkdir(parents=True, exist_ok=True)
    (syn / "messages").mkdir(exist_ok=True)
    cache.mkdir(parents=True, exist_ok=True)
    (syn / "chats.json").write_text(json.dumps(chats))
    (syn / "folders.json").write_text(json.dumps([]))
    for chat_id, items in messages.items():
        (syn / "messages" / f"{chat_id}.json").write_text(json.dumps(items))
        name = "chat-" + hashlib.sha256(chat_id.encode()).hexdigest() + ".json"
        (cache / name).write_text(json.dumps(envelope(items)))
    (cache / "chats.json").write_text(json.dumps(envelope(chats)))
    (cache / "folders.json").write_text(json.dumps(envelope([])))


def keys_of(tree):
    return {e.get("key") for e in tree.get("elements", []) if e.get("key")}


def all_text(tree):
    return " ".join((e.get("text") or "") for e in tree.get("elements", []))


def records(path):
    p = pathlib.Path(path)
    if not p.exists():
        return []
    return [json.loads(line) for line in p.read_text().splitlines() if line.strip()]


def run_case(name, actions, syn, cache, outbound, out, push_payload=None, push_prepare=None, delay=0.0, extra_env=None, extra_args=()):
    keyed = [action["t"] for action in actions if action.get("key")]
    lead = max(0.0, 0.9 - min(keyed)) if keyed else 0.0
    actions = [{**action, "t": action["t"] + lead} for action in actions]
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        home, dirs = root / "home", root / "dirs"
        home.mkdir()
        dirs.mkdir()
        script = root / f"{name}.json"
        script.write_text(json.dumps(actions))
        env = os.environ.copy()
        env.update({
            "HOME": str(home),
            "RUNE_DIRS_ROOT": str(dirs),
            "OPENTEAMS_RUNE_CACHE_DIR": str(cache),
            "OPENTEAMS_RUNE_SYNTHETIC_TEAMS": str(syn),
            "OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND": str(outbound),
            "OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS": "50",
        })
        if extra_env:
            env.update(extra_env)
        worker = None
        if push_payload is not None:
            from teams_pin_fixtures import push
            pathlib.Path(outbound).write_text("")
            def prepare():
                if delay:
                    time.sleep(delay)
                if push_prepare:
                    push_prepare()
            worker = push(syn, pathlib.Path(outbound), "messaging", push_payload, prepare)
        tree_path = out / f"{name}.tree.json"
        snap = out / f"{name}.png"
        result = subprocess.run(
            [BIN, "--teams", "--no-local-server", "--scene", "session", "--settle", "--realtime",
             "--size", "1440x900", "--scale", "1", "--script", str(script),
             "--snap", str(snap), "--tree", str(tree_path), *extra_args],
            env=env, text=True, capture_output=True, timeout=120,
        )
        if worker is not None:
            worker.join(timeout=15)
        (out / f"{name}.log").write_text(result.stdout + "\n" + result.stderr)
        assert result.returncode == 0, (name, result.returncode, result.stderr[-1200:])
        return json.loads(tree_path.read_text())


def graph_fixture(syn, op, body=None, status=200):
    (syn / f"graph-{op}.json").write_text(json.dumps({"status": status, "body": body if body is not None else {}}))


def graph_calls(path):
    return [row for row in records(path) if row.get("type") == "graph"]
