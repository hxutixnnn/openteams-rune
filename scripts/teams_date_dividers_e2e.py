#!/usr/bin/env python3
import datetime
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("DATE_DIVIDERS_PROOF_OUT", "target/date-dividers-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def iso_day(offset_days, hour=12, minute=0):
    now = datetime.datetime.now(datetime.timezone.utc)
    dt = (now - datetime.timedelta(days=offset_days)).replace(hour=hour, minute=minute, second=0, microsecond=0)
    return dt.strftime("%Y-%m-%dT%H:%M:%SZ")


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    ts_old = iso_day(3, 12, 0)
    ts_yest = iso_day(1, 12, 0)
    ts_today_1 = iso_day(0, 11, 0)
    ts_today_2 = iso_day(0, 12, 0)
    chats = [
        {
            "id": "chat-days-1",
            "title": "Timeline Days",
            "preview": "Second message today",
            "unread": False,
            "unread_count": 0,
            "ts": ts_today_2,
            "folder_id": None,
            "members": [
                {"id": ACCOUNT, "name": "Synthetic User"},
                {"id": "8:orgid:sam-1", "name": "Sam Sample"},
            ],
            "muted": False,
            "pinned": False,
            "thread_type": "chat",
            "team_name": "",
            "last_id": "m4",
            "last_sender": "Sam Sample",
        },
    ]
    msgs = [
        {
            "id": "m1",
            "chat_id": "chat-days-1",
            "sender_name": "Sam Sample",
            "sender_id": "8:orgid:sam-1",
            "html": "<p>Older milestone update</p>",
            "arrival": ts_old,
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "delivery": "",
            "compose_time": ts_old,
            "properties": None,
        },
        {
            "id": "m2",
            "chat_id": "chat-days-1",
            "sender_name": "Synthetic User",
            "sender_id": ACCOUNT,
            "html": "<p>Yesterday wrap-up</p>",
            "arrival": ts_yest,
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "delivery": "",
            "compose_time": ts_yest,
            "properties": None,
        },
        {
            "id": "m3",
            "chat_id": "chat-days-1",
            "sender_name": "Sam Sample",
            "sender_id": "8:orgid:sam-1",
            "html": "<p>First message today</p>",
            "arrival": ts_today_1,
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "delivery": "",
            "compose_time": ts_today_1,
            "properties": None,
        },
        {
            "id": "m4",
            "chat_id": "chat-days-1",
            "sender_name": "Synthetic User",
            "sender_id": ACCOUNT,
            "html": "<p>Second message today</p>",
            "arrival": ts_today_2,
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "delivery": "",
            "compose_time": ts_today_2,
            "properties": None,
        },
    ]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / "chat-days-1.json").write_text(json.dumps(msgs))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    name = "chat-" + hashlib.sha256(b"chat-days-1").hexdigest() + ".json"
    (cache_path / name).write_text(json.dumps(envelope(msgs)))
    (cache_path / "chats.json").write_text(json.dumps(envelope(chats)))
    (cache_path / "folders.json").write_text(json.dumps(envelope([])))


def run_case(name, actions, syn, cache, outbound):
    keyed = [action["t"] for action in actions if action.get("key")]
    lead = max(0.0, 0.9 - min(keyed)) if keyed else 0.0
    actions = [{**action, "t": action["t"] + lead} for action in actions]
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        home = root / "home"
        dirs = root / "dirs"
        home.mkdir()
        dirs.mkdir()
        script = root / f"{name}.json"
        script.write_text(json.dumps(actions))
        env = os.environ.copy()
        env["HOME"] = str(home)
        env["RUNE_DIRS_ROOT"] = str(dirs)
        env["OPENTEAMS_RUNE_CACHE_DIR"] = str(cache)
        env["OPENTEAMS_RUNE_SYNTHETIC_TEAMS"] = str(syn)
        env["OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND"] = str(outbound)
        env["OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS"] = "50"
        snap = OUT / f"{name}.png"
        tree = OUT / f"{name}.tree.json"
        res = subprocess.run(
            [BIN, "--teams", "--no-local-server", "--scene", "session", "--settle", "--realtime",
             "--size", "1440x900", "--scale", "1", "--script", str(script),
             "--snap", str(snap), "--tree", str(tree)],
            env=env,
            text=True,
            capture_output=True,
        )
        (OUT / f"{name}.stdout.log").write_text(res.stdout)
        (OUT / f"{name}.stderr.log").write_text(res.stderr)
        if res.returncode != 0:
            print(f"FAIL {name}: exit {res.returncode}\n{res.stderr[-500:]}", file=sys.stderr)
            sys.exit(1)
        return json.loads(tree.read_text())


def divider_labels(tree):
    return [(e.get("text") or "") for e in tree.get("elements", []) if (e.get("key") or "").startswith("teams-date-label-")]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn = tmp / "syn"
        cache = tmp / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        outbound = tmp / "outbound.jsonl"
        seed(syn, cache)

        t_init = run_case("01-multiday-dividers", [{"t": 0.6, "type": "mark", "name": "init"}], syn, cache, outbound)
        labels = divider_labels(t_init)
        assert len(labels) == 3, f"Expected exactly 3 date dividers (older, Yesterday, Today), got: {labels}"
        assert "Yesterday" in labels, f"Expected Yesterday divider: {labels}"
        assert labels.count("Today") == 1, f"Expected exactly one Today divider (no duplicate for same-day messages): {labels}"
        print("PASS multi-day chat renders older formatted date, Yesterday, and single Today divider")

        t_sent = run_case(
            "02-send-reuses-today-divider",
            [
                {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 0.8, "type": "type", "text": "Third today"},
                {"t": 1.6, "type": "tap", "key": "submit", "wait_s": 10},
                {"t": 2.3, "type": "mark", "name": "sent"},
            ],
            syn,
            cache,
            outbound,
        )
        labels_after = divider_labels(t_sent)
        assert labels_after.count("Today") == 1, f"Sending today should reuse Today divider without duplicates: {labels_after}"
        print("PASS sending a new message today reuses Today divider cleanly")

    print("ALL DATE DIVIDERS E2E CHECKS PASSED (2/2)")


if __name__ == "__main__":
    main()
