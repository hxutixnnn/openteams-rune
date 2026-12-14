#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("JUMBO_PROOF_OUT", "target/jumbo-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"
CHAT = "chat-jumbo-1"
SMILE = "\U0001f642"
FIRE = "\U0001f525"


def envelope(payload):
    return {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}


def message(mid, sender_id, sender_name, html, arrival):
    return {
        "id": mid,
        "chat_id": CHAT,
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
        "compose_time": arrival,
        "properties": None,
    }


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [{
        "id": CHAT,
        "title": "Jumbo Proof Chat",
        "preview": "Ready when you are",
        "unread": False,
        "unread_count": 0,
        "ts": "2026-12-13T09:00:00Z",
        "folder_id": None,
        "members": [
            {"id": "synthetic-account", "name": "Synthetic User"},
            {"id": "8:orgid:sam-1", "name": "Sam Sample"},
            {"id": "8:orgid:alex-2", "name": "Alex Rivera"},
            {"id": "8:orgid:jo-3", "name": "Jo Casey"},
            {"id": "8:orgid:lee-4", "name": "Lee Quinn"},
        ],
        "muted": False,
        "pinned": False,
        "thread_type": "chat",
        "team_name": "",
        "last_id": "m4",
        "last_sender": "Lee Quinn",
    }]
    messages = [
        message("m1", "8:orgid:sam-1", "Sam Sample", f"<p>{SMILE}</p>", "2026-12-13T09:00:00Z"),
        message("m2", "8:orgid:alex-2", "Alex Rivera", f"<p>Hi {SMILE}</p>", "2026-12-13T10:00:00Z"),
        message("m3", "8:orgid:jo-3", "Jo Casey", f"<p>{SMILE}{SMILE}{SMILE}{SMILE}</p>", "2026-12-13T11:00:00Z"),
        message(
            "m4",
            "8:orgid:lee-4",
            "Lee Quinn",
            '<p><img itemtype="http://schema.skype.com/Emoji" itemid="fire" alt="' + FIRE + '" '
            'src="https://statics.teams.cdn.office.net/evergreen-assets/personal-expressions/v2/assets/emoticons/fire/default/40_f.png"></p>',
            "2026-12-13T12:00:00Z",
        ),
    ]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / f"{CHAT}.json").write_text(json.dumps(messages))
    name = "chat-" + hashlib.sha256(CHAT.encode()).hexdigest() + ".json"
    (cache_path / name).write_text(json.dumps(envelope(messages)))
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
        env["OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS"] = "50"
        env["OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND"] = str(outbound)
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


def mid_of(raw_id):
    return "msg_teams" + hashlib.sha256(f"{CHAT}\n{raw_id}".encode()).hexdigest()[:24]


def keys_of(tree):
    return {e.get("key") for e in tree.get("elements", []) if e.get("key")}


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn = tmp / "syn"
        cache = tmp / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        outbound = tmp / "outbound.jsonl"
        seed(syn, cache)

        tree = run_case(
            "01-jumbo",
            [{"t": 0.8, "type": "mark", "name": "loaded"}],
            syn,
            cache,
            outbound,
        )
        keys = keys_of(tree)
        single, mixed, four, packed = mid_of("m1"), mid_of("m2"), mid_of("m3"), mid_of("m4")

        assert f"teams-jumbo-{single}" in keys, f"An emoji-only message must render jumbo: {sorted(k for k in keys if 'jumbo' in k)}"
        faces = {f"teams-jumbo-item-{single}-0", f"teams-jumbo-glyph-{single}-0"}
        assert faces & keys, f"Expected a jumbo face for the emoji-only message: {sorted(k for k in keys if 'jumbo' in k)}"
        print("PASS an emoji-only message renders as one jumbo emoji")

        assert f"teams-jumbo-{mixed}" not in keys, "A message mixing words and emoji must not render jumbo"
        print("PASS a message with words and emoji keeps normal rendering")

        assert f"teams-jumbo-{four}" not in keys, "More than three emoji must not render jumbo"
        print("PASS four emoji in one message keep normal rendering")

        assert f"teams-jumbo-{packed}" in keys, f"A Teams emoji image must render jumbo: {sorted(k for k in keys if 'jumbo' in k)}"
        packed_faces = {f"teams-jumbo-item-{packed}-0", f"teams-jumbo-glyph-{packed}-0"}
        assert packed_faces & keys, f"Expected a jumbo face for the emoji image: {sorted(k for k in keys if 'jumbo' in k)}"
        print("PASS a Teams emoji image renders as one jumbo emoji")

    print("ALL JUMBO E2E CHECKS PASSED (4/4)")


if __name__ == "__main__":
    main()
