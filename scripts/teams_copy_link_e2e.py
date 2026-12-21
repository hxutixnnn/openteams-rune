#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
from urllib.parse import quote

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("COPY_LINK_PROOF_OUT", "target/copy-link-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"
SAM = "8:orgid:00000000-0000-0000-0000-0000000000c1"
CHAT = "19:copylink@thread.v2"
INCOMING = "1765500000001"
MINE = "1765500000002"
OUTBOX = "1111111111111111111"
CONTEXT = quote('{"contextType":"chat"}', safe="-._~")


def message(msg_id, sender, sender_id, html, at):
    return {
        "id": msg_id,
        "chat_id": CHAT,
        "sender_name": sender,
        "sender_id": sender_id,
        "html": html,
        "arrival": at,
        "client_message_id": None,
        "reactions": [],
        "links": [],
        "mentions_me": False,
        "mentions": [],
        "reply_to": None,
        "attachments": [],
        "pinned": False,
        "delivery": "",
        "compose_time": at,
        "properties": None,
    }


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [{
        "id": CHAT,
        "title": "Copy Link Chat",
        "preview": "Second note to copy",
        "unread": False,
        "unread_count": 0,
        "ts": "2026-12-13T12:02:00Z",
        "folder_id": None,
        "members": [{"id": ACCOUNT, "name": "Synthetic User"}, {"id": SAM, "name": "Sam Sample"}],
        "muted": False,
        "pinned": False,
        "thread_type": "chat",
        "team_name": "",
        "last_id": MINE,
        "last_sender": "Synthetic User",
    }]
    msgs = [
        message(INCOMING, "Sam Sample", SAM, "<p>First note to copy</p>", "2026-12-13T12:01:00Z"),
        message(MINE, "Synthetic User", ACCOUNT, "<p>Second note to copy</p>", "2026-12-13T12:02:00Z"),
    ]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / f"{CHAT}.json").write_text(json.dumps(msgs))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    cache_path.mkdir(parents=True, exist_ok=True)
    (cache_path / ("chat-" + hashlib.sha256(CHAT.encode()).hexdigest() + ".json")).write_text(json.dumps(envelope(msgs)))
    (cache_path / "chats.json").write_text(json.dumps(envelope(chats)))
    (cache_path / "folders.json").write_text(json.dumps(envelope([])))
    (cache_path / "outbox.json").write_text(json.dumps(envelope([{
        "id": OUTBOX,
        "chat_id": CHAT,
        "kind": "send",
        "message_id": "",
        "text": "Still queued note",
        "arrival": "2026-12-13T12:03:00Z",
        "reply": None,
        "mentions": [],
        "state": "sending",
        "attempts": 0,
        "last_error": None,
        "created_at": 0,
    }])))


def row(chat, msg_id):
    return "msg_teams" + hashlib.sha256(f"{chat}\n{msg_id}".encode()).hexdigest()[:24]


LINK = lambda msg_id: (f"https://teams.microsoft.com/l/message/{quote(CHAT, safe='-._~')}/{quote(msg_id, safe='-._~')}"
                       f"?context={CONTEXT}")


def run_case(name, actions, syn, cache, outbound, external):
    shutil.rmtree(syn, ignore_errors=True)
    shutil.rmtree(cache, ignore_errors=True)
    seed(syn, cache)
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
        outbound.write_text("")
        external.write_text("")
        env = os.environ.copy()
        env["HOME"] = str(home)
        env["RUNE_DIRS_ROOT"] = str(dirs)
        env["OPENTEAMS_RUNE_CACHE_DIR"] = str(cache)
        env["OPENTEAMS_RUNE_SYNTHETIC_TEAMS"] = str(syn)
        env["OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND"] = str(outbound)
        env["OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS"] = "50"
        env["OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL"] = "Teams HTTP 500|10"
        env["OPENTEAMS_RUNE_SYNTHETIC_OUTBOX_BACKOFF_MS"] = "30000"
        env["HARNESS_OPEN_EXTERNAL_LOG"] = str(external)
        env["TZ"] = "UTC"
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


def keys_of(tree):
    return {e.get("key") for e in tree.get("elements", []) if e.get("key")}


def all_text(tree):
    return " ".join((e.get("text") or "") for e in tree.get("elements", []))


def copies(external):
    if not external.exists():
        return []
    lines = [line for line in external.read_text().splitlines() if line.strip()]
    return [entry for entry in map(json.loads, lines) if entry.get("kind") == "copy"]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn, cache = tmp / "syn", tmp / "cache"
        outbound, external = tmp / "outbound.jsonl", tmp / "external.jsonl"
        seed(syn, cache)
        incoming, mine, queued = row(CHAT, INCOMING), row(CHAT, MINE), row(CHAT, "outbox" + OUTBOX)

        t_init = run_case("01-copy-link-present", [{"t": 0.6, "type": "mark", "name": "init"}], syn, cache, outbound, external)
        rows = {e.get("key") for e in t_init.get("elements", []) if (e.get("key") or "").startswith("teams-menu-")}
        assert rows == {f"teams-menu-{incoming}", f"teams-menu-{mine}", f"teams-menu-{queued}"}, rows
        assert copies(external) == [], copies(external)
        print(f"PASS every delivered and queued message renders its actions menu ({sorted(rows)})")

        t_menu = run_case("02-copy-link-offered", [
            {"t": 0.40, "type": "tap", "key": f"teams-menu-{incoming}", "wait_s": 10},
            {"t": 0.8, "type": "mark", "name": "menu"},
        ], syn, cache, outbound, external)
        menu_keys = keys_of(t_menu)
        assert "popup-item-copy" in menu_keys and "popup-item-link" in menu_keys, sorted(k for k in menu_keys if k.startswith("popup-item"))

        t_outbox = run_case("03-copy-link-excluded-for-outbox", [
            {"t": 0.40, "type": "tap", "key": f"teams-menu-{queued}", "wait_s": 10},
            {"t": 0.8, "type": "mark", "name": "menu"},
        ], syn, cache, outbound, external)
        outbox_keys = keys_of(t_outbox)
        assert "popup-item-copy" in outbox_keys, sorted(k for k in outbox_keys if k.startswith("popup-item"))
        assert "popup-item-link" not in outbox_keys, "A queued message has no server id, so it has no link"
        print("PASS Copy link is offered for delivered messages and withheld from queued ones")

        t_link = run_case("04-copy-link-url", [
            {"t": 0.40, "type": "tap", "key": f"teams-menu-{incoming}", "wait_s": 10},
            {"t": 0.6, "type": "tap", "key": "popup-item-link", "wait_s": 10},
            {"t": 1.2, "type": "mark", "name": "copied"},
        ], syn, cache, outbound, external)
        link_keys = keys_of(t_link)
        assert link_keys & {f"teams-copied-badge-{incoming}"}, f"Expected the Copied pill on {incoming}"
        assert link_keys.isdisjoint({f"teams-copied-badge-{mine}", f"teams-copied-badge-{queued}"}), sorted(link_keys)
        recorded = copies(external)
        assert len(recorded) == 1, recorded
        assert recorded[0]["url"] == LINK(INCOMING), recorded[0]
        assert LINK(INCOMING) == (
            "https://teams.microsoft.com/l/message/19%3Acopylink%40thread.v2/1765500000001"
            "?context=%7B%22contextType%22%3A%22chat%22%7D"), LINK(INCOMING)
        print(f"PASS Copy link copies {recorded[0]['url']}")

        t_own = run_case("05-copy-link-own-message", [
            {"t": 0.40, "type": "tap", "key": f"teams-menu-{mine}", "wait_s": 10},
            {"t": 0.6, "type": "tap", "key": "popup-item-link", "wait_s": 10},
            {"t": 1.2, "type": "mark", "name": "copied"},
        ], syn, cache, outbound, external)
        recorded = copies(external)
        assert len(recorded) == 1 and recorded[0]["url"] == LINK(MINE), recorded
        assert f"teams-copied-badge-{mine}" in keys_of(t_own)
        print(f"PASS Copy link on an own message copies {recorded[0]['url']}")

        t_text = run_case("06-copy-message-text-unchanged", [
            {"t": 0.40, "type": "tap", "key": f"teams-menu-{incoming}", "wait_s": 10},
            {"t": 0.6, "type": "tap", "key": "popup-item-copy", "wait_s": 10},
            {"t": 1.2, "type": "mark", "name": "copied"},
        ], syn, cache, outbound, external)
        assert copies(external) == [], "Copy message copies text, so it writes no copy-link record"
        assert f"teams-copied-badge-{incoming}" in keys_of(t_text)
        print("PASS Copy message copies the text and records no link")

    print("ALL COPY LINK E2E CHECKS PASSED (6/6)")


if __name__ == "__main__":
    main()
