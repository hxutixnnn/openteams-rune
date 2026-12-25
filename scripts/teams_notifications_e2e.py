#!/usr/bin/env python3
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True
from teams_mark_all_read_e2e import ALPHA, BETA, seed
from teams_pin_fixtures import alerts, push

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("NOTIFICATIONS_PROOF_OUT", "target/notifications-proof"))
SECRET = "Secret preview text"
PAYLOAD = {
    "resourceType": "NewMessage",
    "resource": {
        "conversationLink": "https://notifications.skype.net/v1/users/ME/conversations/{chat}",
        "id": "m-notify",
        "messagetype": "RichText/Html",
        "content": "<p>Secret preview text</p>",
        "imdisplayname": "Sam Sample",
        "from": "https://notifications.skype.net/v1/users/ME/contacts/8:orgid:sam-1",
    },
}


def store(path, value):
    path.write_text(json.dumps(value))


def env_for(home, dirs, cache, syn, outbound):
    env = os.environ.copy()
    env.update({
        "HOME": str(home),
        "RUNE_DIRS_ROOT": str(dirs),
        "OPENTEAMS_RUNE_CACHE_DIR": str(cache),
        "OPENTEAMS_RUNE_SYNTHETIC_TEAMS": str(syn),
        "OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND": str(outbound),
        "OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS": "50",
        "RUNE_ALLOW_NO_GPU": "1",
    })
    return env


def settings_tree(home, dirs, cache, syn):
    tree = OUT / "settings.tree.json"
    env = env_for(home, dirs, cache, syn, pathlib.Path("/dev/null"))
    result = subprocess.run(
        [BIN, "--teams", "--no-local-server", "--scene", "settings", "--settle", "--renderer", "cpu",
         "--size", "1440x900", "--scale", "1", "--tree", str(tree)],
        env=env, text=True, capture_output=True, timeout=120,
    )
    assert result.returncode == 0, (result.stdout[-800:], result.stderr[-800:])
    return {e.get("key") for e in json.loads(tree.read_text()).get("elements", []) if e.get("key")}


def toggle(key):
    return [
        {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
        {"t": 0.9, "type": "type", "text": "/settings"},
        {"t": 1.5, "type": "key", "name": "Enter"},
        {"t": 2.2, "type": "tap", "key": key, "wait_s": 10},
        {"t": 2.8, "type": "tap", "key": "settings-back", "wait_s": 10},
        {"t": 7.2, "type": "mark", "name": "toggled"},
    ]


def publish(syn, target, text):
    chats_path = syn / "chats.json"
    messages_path = syn / "messages" / f"{target}.json"
    chats = json.loads(chats_path.read_text())
    chat = next(row for row in chats if row["id"] == target)
    messages = json.loads(messages_path.read_text())
    messages.append(dict(messages[0], id="m-notify", html=f"<p>{text}</p>", arrival="2026-12-13T09:06:00Z"))
    chat.update(last_id="m-notify", preview=text, ts="2026-12-13T09:06:00Z")
    store(messages_path, messages)
    store(chats_path, chats)


def run(name, syn, cache, outbound, home, dirs, target, muted=False, actions=None, delay=0.2):
    if muted:
        alerts(syn, [target])
    payload = json.loads(json.dumps(PAYLOAD).replace("{chat}", target))
    publish(syn, target, SECRET)
    worker = push(syn, outbound, "messaging", payload, lambda: time.sleep(delay))
    script = pathlib.Path(dirs) / f"{name}.json"
    store(script, actions or [{"t": 3.4, "type": "mark", "name": name}])
    tree = OUT / f"{name}.tree.json"
    env = env_for(home, dirs, cache, syn, outbound)
    result = subprocess.run(
        [BIN, "--teams", "--no-local-server", "--scene", "session", "--settle", "--realtime",
         "--size", "1440x900", "--scale", "1", "--script", str(script),
         "--tree", str(tree)],
        env=env, text=True, capture_output=True, timeout=120,
    )
    worker.join(timeout=15)
    (OUT / f"{name}.log").write_text(result.stdout + "\n" + result.stderr)
    assert result.returncode == 0, (name, result.stdout[-800:], result.stderr[-800:])
    return [json.loads(line) for line in outbound.read_text().splitlines() if line.strip()]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        home, dirs, cache, syn, outbound = [root / part for part in ("home", "dirs", "cache", "syn", "outbound.jsonl")]
        for path in (home, dirs, cache):
            path.mkdir()
        seed(syn, cache)
        outbound.write_text("")
        keys = settings_tree(home, dirs, cache, syn)
        for key in ("setting-settings-teams-notify", "teams-notify-switch", "setting-settings-teams-notify-preview",
                    "teams-notify-preview-switch", "setting-settings-teams-notify-sound", "teams-notify-sound-switch"):
            assert key in keys, (key, sorted(k for k in keys if "notify" in k))
        print("PASS settings: Teams notifications, message preview and sound switches are on the General page")

        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            home, dirs, cache, syn = [root / part for part in ("home", "dirs", "cache", "syn")]
            for path in (home, dirs, cache):
                path.mkdir()
            seed(syn, cache)
            outbound = root / "outbound.jsonl"
            outbound.write_text("")
            records = [row for row in run("01-on", syn, cache, outbound, home, dirs, BETA) if row["type"] == "notification"]
            assert len(records) == 1, records
            record = records[0]
            assert record["chat"] == BETA and record["messageId"] == "m-notify", record
            assert record["title"].startswith("Teams"), record
            assert record["body"] == "Sam Sample: " + SECRET, record
            assert record["sound"] is True, record
            print("PASS on: one banner for the unread chat with preview and sound")

        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            home, dirs, cache, syn = [root / part for part in ("home", "dirs", "cache", "syn")]
            for path in (home, dirs, cache):
                path.mkdir()
            seed(syn, cache)
            outbound = root / "outbound.jsonl"
            outbound.write_text("")
            records = [row for row in run("02-off", syn, cache, outbound, home, dirs, BETA, actions=toggle("teams-notify-switch"), delay=4.8) if row["type"] == "notification"]
            assert records == [], records
            print("PASS off: no banner while Teams notifications are off")

        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            home, dirs, cache, syn = [root / part for part in ("home", "dirs", "cache", "syn")]
            for path in (home, dirs, cache):
                path.mkdir()
            seed(syn, cache)
            outbound = root / "outbound.jsonl"
            outbound.write_text("")
            records = [row for row in run("03-preview-off", syn, cache, outbound, home, dirs, BETA, actions=toggle("teams-notify-preview-switch"), delay=4.8) if row["type"] == "notification"]
            assert len(records) == 1, records
            assert records[0]["body"] == "New message", records[0]
            assert SECRET not in json.dumps(records[0]), records[0]
            assert records[0]["sound"] is True, records[0]
            print("PASS preview off: the banner keeps the chat name and hides the message text")

        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            home, dirs, cache, syn = [root / part for part in ("home", "dirs", "cache", "syn")]
            for path in (home, dirs, cache):
                path.mkdir()
            seed(syn, cache)
            outbound = root / "outbound.jsonl"
            outbound.write_text("")
            records = [row for row in run("04-sound-off", syn, cache, outbound, home, dirs, BETA, actions=toggle("teams-notify-sound-switch"), delay=4.8) if row["type"] == "notification"]
            assert len(records) == 1, records
            assert records[0]["sound"] is False and SECRET in records[0]["body"], records[0]
            print("PASS sound off: the banner posts without a sound")

        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            home, dirs, cache, syn = [root / part for part in ("home", "dirs", "cache", "syn")]
            for path in (home, dirs, cache):
                path.mkdir()
            seed(syn, cache)
            outbound = root / "outbound.jsonl"
            outbound.write_text("")
            records = [row for row in run("05-open-chat", syn, cache, outbound, home, dirs, ALPHA) if row["type"] == "notification"]
            assert records == [], records
            print("PASS open chat: a message in the selected chat posts no banner")

        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            home, dirs, cache, syn = [root / part for part in ("home", "dirs", "cache", "syn")]
            for path in (home, dirs, cache):
                path.mkdir()
            seed(syn, cache)
            outbound = root / "outbound.jsonl"
            outbound.write_text("")
            records = [row for row in run("06-muted", syn, cache, outbound, home, dirs, BETA, muted=True) if row["type"] == "notification"]
            assert records == [], records
            print("PASS muted: a muted chat posts no banner")

    print("ALL TEAMS NOTIFICATIONS E2E CHECKS PASSED (7/7)")


if __name__ == "__main__":
    main()
