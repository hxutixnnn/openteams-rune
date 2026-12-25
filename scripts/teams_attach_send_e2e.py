import hashlib
import html
import json
import os
import pathlib
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from teams_new_chat_e2e import BIN, EXISTING, SAM, seed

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
FILE = "Project #4.txt"
FILE_BYTES = b"Project notes and priorities\n"
SITE = "https://example-my.sharepoint.com/personal/synthetic_example_test"
SITE_FOLDER = SITE + "/Documents/Microsoft%20Teams%20Chat%20Files/"
OBJECT_URL = SITE_FOLDER + "Project%20%234%20%281%29.txt"
SHARE_URL = "https://example-my.sharepoint.com/:t:/g/personal/synthetic_example_test/open"
FILE_ID = "00000000-0000-0000-0000-000000000044"
IDS = {"listId": "list", "listItemUniqueId": FILE_ID, "siteId": "site", "webId": "web", "siteUrl": SITE}
ITEM = {"id": "drive-item", "name": "Project #4 (1).txt", "webDavUrl": OBJECT_URL,
        "sharepointIds": IDS, "parentReference": {"driveId": "drive"}}
AVAILABILITY = {"type": "file_availability", "method": "POST",
                "url": "https://teams.cloud.microsoft/api/mt/synthetic/beta/me/files/availability"}
SCOPE = {"type": "sharepoint_scope", "scope": "https://example-my.sharepoint.com/.default"}
UPLOAD = {"type": "file_upload", "method": "PUT", "prefer": "manualRedirect,pacToken=N",
          "url": SITE + "/_api/v2.0/drive/root:/Microsoft%20Teams%20Chat%20Files/Project%20%234.txt:/content?@name.conflictBehavior=rename&$select=*,sharepointIds,webDavUrl",
          "contentType": "application/octet-stream", "scenario": "ShareUploadFile", "scenarioType": "AUO",
          "bytes": len(FILE_BYTES), "sha256": hashlib.sha256(FILE_BYTES).hexdigest()}
VERIFY = {"type": "verify_recipients", "method": "GET",
          "url": "https://teams.cloud.microsoft/api/csa/synthetic/api/v2/teams/users/me/chats?pageSize=50"}
INVITE = {"type": "file_invite", "method": "POST", "prefer": "ReturnSpecificErrorCode,getDefaultLink",
          "scenario": "TeamsFiles", "url": SITE + f"/_api/v2.0/sites/root/items/{FILE_ID}/driveItem/invite",
          "body": {"recipients": [{"objectId": SAM.removeprefix("8:orgid:")}]}}
CARD = {"itemid": FILE_ID, "id": FILE_ID, "fileName": ITEM["name"], "title": ITEM["name"], "fileType": "txt", "type": "txt",
        "fileInfo": {"itemId": "drive-item", "fileUrl": OBJECT_URL, "siteUrl": SITE, "serverRelativeUrl": "",
                     "shareUrl": SHARE_URL, "shareId": "link-id"},
        "fileChicletState": {"serviceName": "p2p", "state": "active"}, "@type": "http://schema.skype.com/File",
        "version": 2, "baseUrl": SITE, "objectUrl": OBJECT_URL, "state": "active", "isUploadError": False,
        "botFileProperties": {}, "filePreview": {}, "sharepointIds": {**IDS, "driveId": "drive"}}


def tap(t, key):
    return {"t": t, "type": "tap", "key": key, "wait_s": 10}


def run(name, steps, delay=0, fail=False, partial=False, opened=False):
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache = root / "syn", root / "cache"
        seed(syn, cache)
        (syn / FILE).write_bytes(FILE_BYTES)
        (syn / "picked-file").write_text(FILE)
        grant = {"id": "link-id", "link": {"webUrl": SHARE_URL}}
        if partial:
            grant["failedRecipientResults"] = [{"error": {"code": "accessDenied"}}]
        (syn / "upload.json").write_text(json.dumps({
            "regionGtms": {"ams": VIEW + "/", "amsV2": MEDIA + "/"},
            "delayMs": delay,
            "objects": [{"id": "first-id", "status": 503 if fail else 201}, {"id": "retry-id", "status": 204}],
            "availability": {"personalSiteUrl": SITE, "personalRootFolderUrl": SITE + "/Documents"},
            "files": [{"error": 503} if fail else ITEM, ITEM],
            "invite": {"value": [grant]},
        }))
        home, dirs, outbound = root / "home", root / "dirs", root / "outbound.jsonl"
        home.mkdir()
        dirs.mkdir()
        external = root / "opened.jsonl"
        env = dict(os.environ, HOME=str(home), RUNE_DIRS_ROOT=str(dirs), HARNESS_OPEN_EXTERNAL_LOG=str(external),
                   OPENTEAMS_RUNE_CACHE_DIR=str(cache), OPENTEAMS_RUNE_SYNTHETIC_TEAMS=str(syn),
                   OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND=str(outbound), OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS="40")
        drop_file = {"t": 1.4, "drop_files": {"key": "composer", "paths": [str(syn / FILE)], "hover": 0.1, "wait_s": 10}}
        actions = [{"t": 1.0, "type": "click", "key": "composer", "wait_s": 10}]
        actions.extend(drop_file if step == "drop-file" else step for step in steps)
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
        if opened:
            opens = [json.loads(line) for line in external.read_text().splitlines()]
            assert [(e["kind"], e["url"]) for e in opens] == [("openExternal", SHARE_URL)], opens
            (OUT / f"{name}.opened.json").write_text(json.dumps(opens, indent=2))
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


def files():
    picker = tap(1.4, "teams-attach")
    keys, labels, events = run("file-upload", [picker, mark(2.2)], delay=30000)
    assert "Attach files" in labels and "Cancel Upload" in labels and FILE in labels, labels
    assert events == [AVAILABILITY, SCOPE], events
    keys, labels, events = run("file-cancel", ["drop-file", tap(2.0, "teams-upload-remove-0"), mark(3.9)], delay=20000)
    assert "teams-attachment-0" not in keys and events == [AVAILABILITY, SCOPE], events
    print("PASS browse and cancel a file upload before PUT or sharing")
    keys, labels, events = run("file-failure", ["drop-file", mark(2.5)], fail=True)
    assert "Retry upload" in labels and "Upload failed (HTTP 503)" in labels
    upload = [AVAILABILITY, SCOPE, UPLOAD]
    assert events == upload, events
    other = "ib-ses_teams" + hashlib.sha256(EXISTING.encode()).hexdigest()[:24]
    keys, labels, events = run("chat-switch", ["drop-file", tap(2.0, other), mark(3.7)], delay=1050)
    assert "Existing direct history" in labels and "teams-attachment-0" not in keys, labels
    assert events == upload, events
    print("PASS an upload that finishes in the background does not follow the user to another chat")
    share = [VERIFY, SCOPE, INVITE]
    keys, labels, events = run("partial", [picker, tap(2.5, "submit"), mark(4.2)], partial=True)
    assert events == upload + share and "Failed" in labels and "Sent" not in labels, (events, labels)
    print("PASS a partial sharing result blocks message delivery")
    for retry in [False, True]:
        name = "file-drop-retry" if retry else "browse-and-open"
        caption = "For review" if retry else ""
        actions = ["drop-file", tap(2.2, "teams-upload-retry-0"),
                   {"t": 2.7, "type": "click", "key": "composer"}, {"t": 3.0, "type": "type", "text": caption}] if retry else [picker]
        keys, labels, events = run(name, actions + [tap(3.5, "submit"), tap(4.8, "teams-open-attachment"), mark(5.5)],
                                    fail=retry, opened=True)
        assert events[:-1] == upload * (2 if retry else 1) + share, events
        sent = events[-1]
        assert json.loads(sent.pop("files")) == [CARD], sent
        client_id = sent["clientmessageid"]
        assert client_id.isdigit() and len(client_id) == 19
        assert sent == {"chat": CHAT, "text": caption, "messageType": "RichText/Html",
                        "content": f"<p>{caption}</p>" if caption else "", "replyTo": None, "mentions": [],
                        "clientmessageid": client_id, "amsreferences": []}, sent
        assert "teams-outgoing" in keys and "teams-attachment-0" not in keys
        assert "Sent" in labels and ITEM["name"] in labels and "TXT" in labels, labels
        print(f"PASS {name}: uploaded bytes, chat roster, permission, complete file card and exact open URL")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    keys, labels, events = run("uploading", [PASTE, mark(2.1)], delay=30000)
    assert "teams-attach" in keys and "teams-upload-thumb" in keys and "Cancel Upload" in labels, (labels, events)
    assert any((label or "").startswith("Uploading") for label in labels)
    assert events == [DISCOVER, CREATE], events
    keys, labels, events = run("cancel", [DROP, tap(2.0, "teams-upload-remove-0"), mark(3.9)], delay=20000)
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
    files()


if __name__ == "__main__":
    main()
