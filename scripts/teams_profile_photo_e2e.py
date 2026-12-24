#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("PROFILE_PHOTO_PROOF_OUT", "target/profile-photo-proof"))
CHAT = "chat-photo-1"
PHOTO = pathlib.Path("apps/desktop/assets/teams-inline.png").resolve()
BASE = "https://graph.microsoft.com/v1.0/me/photo/$value"
OWN_KEY = "photo:synthetic-account"


def fixture(root, status=200):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(CHAT, "Photo Proof")]
    messages = {CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Hello</p>")]}
    fx.seed(syn, cache, chats, messages)
    (syn / "profile-photo.json").write_text(json.dumps({"status": status}))
    (cache / "avatars.json").write_text(json.dumps(fx.envelope({OWN_KEY: {"fetched_at": 1, "failed": False}})))
    images = cache / "images"
    images.mkdir(exist_ok=True)
    (images / hashlib.sha256(OWN_KEY.encode()).hexdigest()).write_bytes(b"old-avatar")
    return syn, cache, outbound


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    raw = PHOTO.read_bytes()
    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        tree = fx.run_case(
            "01-update-photo",
            [
                {"t": 0.9, "type": "click", "key": "teams-profile", "wait_s": 10},
                {"t": 1.4, "type": "click", "key": "teams-profile-photo", "wait_s": 10},
                {"t": 1.7, "type": "file-dialog", "path": str(PHOTO)},
                {"t": 3.0, "type": "mark", "name": "updated"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-profile-photo-status" in keys and "Profile picture updated" in text, (keys, text)
        calls = [row for row in fx.records(outbound) if row.get("type") == "profile_photo"]
        assert len(calls) == 1, calls
        assert calls[0] == {
            "type": "profile_photo",
            "method": "PUT",
            "url": BASE,
            "contentType": "image/png",
            "bytes": len(raw),
            "sha256": hashlib.sha256(raw).hexdigest(),
            "authorization": "Bearer synthetic-graph",
        }, calls[0]
        index = json.loads((cache / "avatars.json").read_text())["payload"]
        assert OWN_KEY not in index, index
        image_path = cache / "images" / hashlib.sha256(OWN_KEY.encode()).hexdigest()
        assert not image_path.exists(), image_path
        print("PASS changing the profile picture sends the exact Graph PUT and invalidates the cached avatar")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td), status=403)
        outbound.write_text("")
        tree = fx.run_case(
            "02-photo-error",
            [
                {"t": 0.9, "type": "click", "key": "teams-profile", "wait_s": 10},
                {"t": 1.4, "type": "click", "key": "teams-profile-photo", "wait_s": 10},
                {"t": 1.7, "type": "file-dialog", "path": str(PHOTO)},
                {"t": 3.0, "type": "mark", "name": "failed"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-profile-photo-error" in keys and "HTTP 403" in text, (keys, text)
        assert "teams-profile-photo-status" not in keys, keys
        index = json.loads((cache / "avatars.json").read_text())["payload"]
        assert OWN_KEY in index, index
        print("PASS a rejected profile picture shows the Graph error and keeps the cached avatar")

    print("ALL PROFILE PHOTO E2E CHECKS PASSED (2/2)")


if __name__ == "__main__":
    main()
