#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("IMAGE_ACTIONS_PROOF_OUT", "target/image-actions-proof"))
SOURCE = pathlib.Path(__file__).resolve().parents[1] / "apps/desktop/assets/teams-inline.png"
SHA = "b367f386504445e4fe282be227b9021467a83efeb3462778af2cb889bf6a170c"
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"
SAM = "8:orgid:00000000-0000-0000-0000-0000000000c1"
CHAT = "19:images@thread.v2"
URL = "https://statics.teams.cdn.office.net/openteams/inline.png"


def envelope(payload):
    return {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}


def seed(cache, media, html=None):
    media.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(SOURCE, media / "inline.png")
    (media / "media.json").write_text(json.dumps({URL: "inline.png"}))
    cache.mkdir(parents=True, exist_ok=True)
    (cache / "images").mkdir(exist_ok=True)
    chats = [{
        "id": CHAT,
        "title": "Image Chat",
        "preview": "Inline picture",
        "unread": False,
        "unread_count": 0,
        "ts": "1765500000",
        "folder_id": None,
        "members": [{"id": SAM, "name": "Sam Sample"}],
        "muted": False,
        "thread_type": "chat",
        "team_name": "",
        "last_id": "1765500000001",
        "last_sender": "Sam Sample",
    }]
    msgs = [{
        "id": "1765500000001",
        "chat_id": CHAT,
        "sender_name": "Sam Sample",
        "sender_id": SAM,
        "html": html or f'<p>Inline picture</p><img src="{URL}">',
        "arrival": "1765500000",
        "client_message_id": None,
        "reactions": [],
        "links": [],
        "mentions_me": False,
        "mentions": [],
        "reply_to": None,
        "attachments": [],
        "pinned": False,
        "compose_time": "",
        "properties": None,
    }]
    (cache / "chats.json").write_text(json.dumps(envelope(chats)))
    (cache / "folders.json").write_text(json.dumps(envelope([])))
    (cache / ("chat-" + hashlib.sha256(CHAT.encode()).hexdigest() + ".json")).write_text(json.dumps(envelope(msgs)))
    return chats, msgs


def run_case(name, actions, cache, media, drag, external):
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        home, dirs = root / "home", root / "dirs"
        home.mkdir()
        dirs.mkdir()
        script = root / f"{name}.json"
        script.write_text(json.dumps(actions))
        external.write_text("")
        env = os.environ.copy()
        env["HOME"] = str(home)
        env["RUNE_DIRS_ROOT"] = str(dirs)
        env["OPENTEAMS_RUNE_CACHE_DIR"] = str(cache)
        env["HARNESS_OPEN_EXTERNAL_LOG"] = str(external)
        env["TMPDIR"] = str(drag)
        env["TZ"] = "UTC"
        snap = OUT / f"{name}.png"
        tree = OUT / f"{name}.tree.json"
        res = subprocess.run(
            [BIN, "--teams", "--no-local-server", "--scene", "session", "--settle", "--realtime",
             "--size", "1440x900", "--scale", "1", "--teams-media-dir", str(media),
             "--script", str(script), "--snap", str(snap), "--tree", str(tree)],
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


def elements_of(tree, key):
    return [e for e in tree.get("elements", []) if e.get("key") == key]


def digest(path):
    return hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest()


def written(drag):
    return [path for path in pathlib.Path(drag, "opencode-drag").rglob("*") if path.is_file()]


def open_menu(name, extra, cache, media, drag, external):
    return run_case(name, [
        {"t": 0.3, "type": "move", "key": "img", "wait_s": 30},
        {"t": 1.0, "type": "secondary-click", "key": "img", "wait_s": 10},
    ] + extra, cache, media, drag, external)


def main():
    os.umask(0o077)
    OUT.mkdir(parents=True, exist_ok=True)
    assert digest(SOURCE) == SHA, digest(SOURCE)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        drag = tmp / "drag"
        cache, media = tmp / "cache", tmp / "media"
        external = tmp / "external.jsonl"
        seed(cache, media)
        shutil.rmtree(drag, ignore_errors=True)
        drag.mkdir(parents=True)

        tree = run_case("01-image-renders", [{"t": 0.6, "type": "mark", "name": "ready"}],
                        cache, media, drag, external)
        images = elements_of(tree, "img")
        assert any(e.get("role") == "button" and e.get("label") == "image" for e in images), images
        assert "Inline picture" in all_text(tree), all_text(tree)[:400]
        print("PASS the seeded message renders its image")

        tree = open_menu("02-image-menu-items", [{"t": 1.6, "type": "mark", "name": "menu"}],
                         cache, media, drag, external)
        keys = keys_of(tree)
        for item in ("popup-item-image-copy", "popup-item-image-save", "popup-item-image-open"):
            assert item in keys, sorted(k for k in keys if k.startswith("popup-item"))
        print("PASS right-clicking the image offers Copy Image, Save Image As and Open")

        saved = (OUT / "saved-inline.png").resolve()
        saved.unlink(missing_ok=True)
        open_menu("03-image-save", [
            {"t": 1.4, "type": "tap", "key": "popup-item-image-save", "wait_s": 10},
            {"t": 1.8, "type": "file-dialog", "path": str(saved)},
            {"t": 2.6, "type": "mark", "name": "saved"},
        ], cache, media, drag, external)
        assert saved.is_file(), "Save Image As writes the chosen file"
        assert digest(saved) == SHA, digest(saved)
        print(f"PASS Save Image As writes {saved} with the image's exact bytes ({SHA})")

        shutil.rmtree(drag, ignore_errors=True)
        drag.mkdir(parents=True)
        open_menu("04-image-copy", [
            {"t": 1.4, "type": "tap", "key": "popup-item-image-copy", "wait_s": 10},
            {"t": 2.2, "type": "mark", "name": "copied"},
        ], cache, media, drag, external)
        files = written(drag)
        assert len(files) == 1, files
        assert digest(files[0]) == SHA, digest(files[0])
        print(f"PASS Copy Image stages {files[0].name} with the image's exact bytes")

        shutil.rmtree(drag, ignore_errors=True)
        drag.mkdir(parents=True)
        open_menu("05-image-open", [
            {"t": 1.4, "type": "tap", "key": "popup-item-image-open", "wait_s": 10},
            {"t": 2.6, "type": "mark", "name": "opened"},
        ], cache, media, drag, external)
        files = written(drag)
        assert len(files) == 1, files
        staged = files[0]
        assert digest(staged) == SHA, digest(staged)
        assert staged.parent.parent == drag / "opencode-drag", staged
        print(f"PASS Open stages {staged.name} with the image's exact bytes; the OS reveal needs the GUI pass")

        seed(cache, media, f'<p>Inline picture</p><img data-alt="wrong" src="{URL}" alt="Quarterly chart">')
        tree = run_case("06-image-alt", [{"t": 0.6, "type": "mark", "name": "ready"}],
                        cache, media, drag, external)
        images = elements_of(tree, "img")
        assert any(e.get("role") == "button" and e.get("label") == "Quarterly chart" for e in images), images
        print("PASS image alt text names the image control")

        seed(cache, media, f'<p>Inline picture</p><img src="{URL}" alt="See [chart] *draft*">')
        tree = run_case("07-image-alt-escaped", [{"t": 0.6, "type": "mark", "name": "ready"}],
                        cache, media, drag, external)
        images = elements_of(tree, "img")
        assert any(e.get("role") == "button" and e.get("label") == "See [chart] *draft*" for e in images), images
        print("PASS alt text preserves Markdown punctuation literally")

        missing_cache, missing_media = tmp / "missing-cache", tmp / "missing-media"
        seed(missing_cache, missing_media, f'<p>Inline picture</p><img src="{URL}" alt="Offline chart">')
        (missing_media / "media.json").write_text("{}")
        tree = run_case("08-image-alt-offline", [{"t": 0.6, "type": "mark", "name": "ready"}],
                        missing_cache, missing_media, drag, external)
        assert not elements_of(tree, "img"), elements_of(tree, "img")
        assert any("Offline chart" in (e.get("text") or "") for e in tree.get("elements", [])), all_text(tree)
        print("PASS unreadable images retain their alt text without an image control")

    print("ALL IMAGE ACTION E2E CHECKS PASSED (8/8)")


if __name__ == "__main__":
    main()
