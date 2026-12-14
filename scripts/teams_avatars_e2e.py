#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import struct
import subprocess
import sys
import tempfile
import time
import zlib

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("AVATARS_PROOF_OUT", "target/avatars-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"
SAM = "11111111-1111-1111-1111-111111111111"
ALEX = "22222222-2222-2222-2222-222222222222"
SAM_KEY = f"photo:{SAM}"
GROUP_KEY = "groupphoto:" + json.dumps(
    [
        {"userId": f"8:orgid:{oid}", "displayName": name}
        for oid, name in sorted([(SAM, "Sam Sample"), (ALEX, "Alex Rivera")], key=lambda member: member[1])
    ],
    separators=(",", ":"),
)


def envelope(payload):
    return {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}


def png_bytes(width=8, height=8, rgb=(0, 120, 255)):
    raw = b"".join(b"\x00" + bytes(rgb) * width for _ in range(height))

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw))
        + chunk(b"IEND", b"")
    )


def message(chat_id, mid, sender_id, sender_name, html):
    return {
        "id": mid,
        "chat_id": chat_id,
        "sender_name": sender_name,
        "sender_id": sender_id,
        "html": html,
        "arrival": "2026-12-13T09:00:00Z",
        "client_message_id": None,
        "reactions": [],
        "links": [],
        "mentions_me": False,
        "mentions": [],
        "reply_to": None,
        "attachments": [],
        "pinned": False,
        "compose_time": "2026-12-13T09:00:00Z",
        "properties": None,
    }


def chat(chat_id, title, members):
    return {
        "id": chat_id,
        "title": title,
        "preview": "Ready when you are",
        "unread": False,
        "unread_count": 0,
        "ts": "2026-12-13T09:00:00Z",
        "folder_id": None,
        "members": members,
        "muted": False,
        "pinned": False,
        "thread_type": "chat",
        "team_name": "",
        "last_id": "m1",
        "last_sender": members[-1]["name"],
    }


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    sam = {"id": f"8:orgid:{SAM}", "name": "Sam Sample"}
    alex = {"id": f"8:orgid:{ALEX}", "name": "Alex Rivera"}
    me = {"id": "synthetic-account", "name": "Synthetic User"}
    chats = [
        chat("chat-avatar-1", "Avatar Proof Chat", [me, sam]),
        chat("chat-avatar-2", "Group Avatar Chat", [me, sam, alex]),
    ]
    by_chat = {
        "chat-avatar-1": [message("chat-avatar-1", "m1", f"8:orgid:{SAM}", "Sam Sample", "<p>Ready when you are</p>")],
        "chat-avatar-2": [message("chat-avatar-2", "m2", f"8:orgid:{SAM}", "Sam Sample", "<p>Group ready</p>")],
    }
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    for chat_id, messages in by_chat.items():
        (dir_path / "messages" / f"{chat_id}.json").write_text(json.dumps(messages))
        name = "chat-" + hashlib.sha256(chat_id.encode()).hexdigest() + ".json"
        (cache_path / name).write_text(json.dumps(envelope(messages)))
    (cache_path / "chats.json").write_text(json.dumps(envelope(chats)))
    (cache_path / "folders.json").write_text(json.dumps(envelope([])))


def run_case(name, actions, syn, cache, photos):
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
        env["OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND"] = str(root / "outbound.jsonl")
        env["OPENTEAMS_RUNE_SYNTHETIC_PHOTOS"] = str(photos)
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


def labels(tree):
    return [e.get("label") or "" for e in tree.get("elements", [])]


def avatar_index(cache):
    path = pathlib.Path(cache) / "avatars.json"
    if not path.exists():
        return {}
    return json.loads(path.read_text())["payload"]


def cached_images(cache):
    images = pathlib.Path(cache) / "images"
    return sorted(p.name for p in images.iterdir()) if images.exists() else []


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn = tmp / "syn"
        cache = tmp / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        photos = tmp / "photos"
        photos.mkdir()
        seed(syn, cache)
        (photos / "sam.png").write_bytes(png_bytes())
        (photos / "group.png").write_bytes(png_bytes(8, 8, (200, 40, 40)))
        (photos / "photos.json").write_text(json.dumps({SAM_KEY: "sam.png", GROUP_KEY: "group.png"}))
        wait = [{"t": 4.0, "type": "mark", "name": "landed"}]

        tree = run_case("01-person-photo", wait, syn, cache, photos)
        assert "Profile photo" in labels(tree), f"Expected a rendered profile photo: {sorted(set(labels(tree)))[:40]}"
        index = avatar_index(cache)
        assert index.get(SAM_KEY, {}).get("failed") is False, index
        assert cached_images(cache), "Expected cached avatar bytes on disk"
        print("PASS a queued profile photo lands, renders and is recorded fresh in the avatar index")

        group = run_case("02-group-photo", wait, syn, cache, photos)
        assert "Profile photo" in labels(group), "Expected the group picture to render"
        index = avatar_index(cache)
        assert index.get(GROUP_KEY, {}).get("failed") is False, index
        print("PASS a two-person chat renders its dedicated group picture")

        (photos / "photos.json").write_text(json.dumps({}))
        (cache / "avatars.json").write_text(json.dumps(envelope({})))
        for image in (pathlib.Path(cache) / "images").glob("*"):
            image.unlink()
        missing = run_case("03-missing-photo", wait, syn, cache, photos)
        assert "Profile photo" not in labels(missing), "A 404 photo must fall back to initials"
        index = avatar_index(cache)
        assert index.get(SAM_KEY, {}).get("failed") is True, index
        print("PASS a failed photo fetch falls back to initials and records the retry cooldown")

        stale_at = int(time.time()) - 8 * 24 * 60 * 60
        (cache / "avatars.json").write_text(json.dumps(envelope({SAM_KEY: {"fetched_at": stale_at, "failed": False}})))
        images = pathlib.Path(cache) / "images"
        images.mkdir(exist_ok=True)
        (images / hashlib.sha256(SAM_KEY.encode()).hexdigest()).write_bytes(png_bytes(8, 8, (10, 10, 10)))
        (photos / "photos.json").write_text(json.dumps({SAM_KEY: "sam.png"}))
        refreshed = run_case("04-stale-refresh", wait, syn, cache, photos)
        assert "Profile photo" in labels(refreshed), "A cached photo must keep rendering while it refreshes"
        entry = avatar_index(cache).get(SAM_KEY, {})
        assert entry.get("failed") is False and entry.get("fetched_at", 0) > stale_at, entry
        print("PASS a photo older than seven days serves from cache and refreshes in the background")

    print("ALL AVATAR E2E CHECKS PASSED (4/4)")


if __name__ == "__main__":
    main()
