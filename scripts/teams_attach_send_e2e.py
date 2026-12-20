import hashlib
import html
import json
import os
import pathlib
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from teams_new_chat_e2e import BIN, seed

OUT = pathlib.Path(os.environ.get("ATTACH_SEND_PROOF_OUT", "target/attach-send-proof"))
CHAT = "19:previous@thread.v2"
MEDIA = "https://example.asyncgw.teams.microsoft.com"
VIEW = "https://example-api.asm.skype.com"
PNG = pathlib.Path("apps/desktop/assets/teams-inline.png").resolve()
DISCOVER = {"type": "media_discovery", "method": "POST", "url": "https://teams.microsoft.com/api/authsvc/v1.0/authz"}
CREATE = {"type": "media_create", "method": "POST", "url": MEDIA + "/v1/objects/", "sharingMode": "Inline",
          "body": {"type": "pish/image", "permissions": {CHAT: ["read"]}, "sharingMode": "Inline",
                   "filename": "MicrosoftTeams-image.png"}}
PASTE = {"t": 1.4, "paste": {"png": str(PNG)}}
DROP = {"t": 1.4, "drop_files": {"paths": [str(PNG)], "key": "composer", "hover": 0.1, "wait_s": 10}}


def tap(t, key):
    return {"t": t, "type": "tap", "key": key, "wait_s": 10}


def run(name, steps, delay=0, fail=False):
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache = root / "syn", root / "cache"
        seed(syn, cache)
        (syn / "upload.json").write_text(json.dumps({
            "regionGtms": {"ams": VIEW + "/", "amsV2": MEDIA + "/"},
            "delayMs": delay,
            "objects": [{"id": "first-id", "status": 503 if fail else 201}, {"id": "retry-id", "status": 204}],
        }))
        home, dirs, outbound = root / "home", root / "dirs", root / "outbound.jsonl"
        home.mkdir()
        dirs.mkdir()
        env = dict(os.environ, HOME=str(home), RUNE_DIRS_ROOT=str(dirs),
                   OPENTEAMS_RUNE_CACHE_DIR=str(cache), OPENTEAMS_RUNE_SYNTHETIC_TEAMS=str(syn),
                   OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND=str(outbound), OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS="40")
        actions = [{"t": 1.0, "type": "click", "key": "composer", "wait_s": 10}, *steps]
        script = root / "actions.json"
        script.write_text(json.dumps(actions))
        tree = OUT / f"{name}.tree.json"
        result = subprocess.run(
            [BIN, "--teams", "--no-local-server", "--scene", "session", "--settle", "--realtime",
             "--size", "1440x900", "--scale", "1", "--script", str(script),
             "--snap", str(OUT / f"{name}.png"), "--tree", str(tree)],
            env=env, text=True, capture_output=True, timeout=90,
        )
        (OUT / f"{name}.stderr.log").write_text(result.stderr)
        assert result.returncode == 0, (name, result.returncode, result.stderr[-600:])
        elements = json.loads(tree.read_text())["elements"]
        events = [json.loads(line) for line in outbound.read_text().splitlines() if line.strip()]
        events = [e for e in events if e.get("type") not in ("chat_settings", "reaction_window")]
        (OUT / f"{name}.outbound.json").write_text(json.dumps(events, indent=2))
        return {e.get("key") for e in elements}, [e.get("text") or e.get("label") for e in elements], events


def mark(t):
    return {"t": t, "type": "mark", "name": "capture"}


def put(object_id):
    raw = PNG.read_bytes()
    return {"type": "media_upload", "method": "PUT", "url": MEDIA + f"/v1/objects/{object_id}/content/imgpsh",
            "contentType": "application/octet-stream", "bytes": len(raw), "sha256": hashlib.sha256(raw).hexdigest()}


def check_image(name, steps, caption="", retry=False):
    keys, labels, events = run(name, steps + [mark(4.4)], fail=retry)
    oid = "retry-id" if retry else "first-id"
    expected = [DISCOVER, CREATE, put("first-id")]
    if retry:
        expected += [DISCOVER, CREATE, put(oid)]
    assert events[:-1] == expected, (name, events)
    client_id = events[-1]["clientmessageid"]
    assert client_id.isdigit() and len(client_id) == 19
    url = VIEW + f"/v1/objects/{oid}/views/imgo"
    content = f"<p>{html.escape(caption)}</p>" if caption else ""
    content += f'<p><img id="{oid}" itemid="{oid}" href="{url}" target-src="{url}" src="{url}" itemtype="http://schema.skype.com/AMSImage"></p>'
    assert events[-1] == {"chat": CHAT, "text": caption, "messageType": "RichText/Html", "content": content,
                          "replyTo": None, "mentions": [], "clientmessageid": client_id, "amsreferences": [oid], "files": "[]"}, events[-1]
    assert "teams-outgoing" in keys and "teams-attachment-0" not in keys, name
    assert "image" in labels and "Sent" in labels, (name, labels)
    if caption:
        assert caption in [label.replace("\u2066", "").replace("\u2069", "") for label in labels if label], (name, labels)
    print(f"PASS {name}: exact image creation, bytes, references and outgoing message")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    keys, labels, events = run("uploading", [PASTE, mark(2.1)], delay=3500)
    assert "teams-attach" in keys and "teams-upload-thumb" in keys and "Cancel Upload" in labels, (labels, events)
    assert any((label or "").startswith("Uploading") for label in labels)
    assert events == [DISCOVER, CREATE], events
    keys, labels, events = run("cancel", [DROP, tap(2.0, "teams-upload-remove-0"), mark(3.9)], delay=1600)
    assert "teams-attachment-0" not in keys and events == [DISCOVER, CREATE], events
    print("PASS upload progress, thumbnail and cancellation before any bytes or message are sent")
    keys, labels, events = run("failed", [PASTE, mark(2.5)], fail=True)
    assert "Retry upload" in labels and "Upload failed (HTTP 503)" in labels, labels
    assert events == [DISCOVER, CREATE, put("first-id")], events
    keys, labels, events = run("ready", [DROP, mark(2.6)])
    assert "Ready to send" in labels and "Remove" in labels and "teams-upload-thumb" in keys, labels
    assert events == [DISCOVER, CREATE, put("first-id")], events
    print("PASS failed and ready attachments wait for the user")
    caption = "Draft <2> & photo"
    check_image("paste-caption", [PASTE, {"t": 2.1, "type": "type", "text": caption}, tap(2.9, "submit")], caption)
    check_image("drop-image-only", [DROP, tap(2.9, "submit")])
    check_image("retry", [PASTE, tap(2.2, "teams-upload-retry-0"), tap(3.2, "submit")], retry=True)


if __name__ == "__main__":
    main()
