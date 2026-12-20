import hashlib
import json
import os
import pathlib
import shutil
import sys
import tempfile
import uuid
from urllib.parse import quote

sys.dont_write_bytecode = True
import teams_drafts_e2e as harness

OUT = pathlib.Path(os.environ.get("LINK_PREVIEWS_PROOF_OUT", "target/link-previews-proof"))
BASE = "https://us-api.asyncgw.teams.microsoft.com/urlp"
URL = "https://guide.example.org/start?a=1&b=2"
OTHER = "https://docs.example.org/notes"
IMG = BASE + "/v1/url/content?url=https%3A%2F%2Fguide.example.org%2Fimage.png"
TITLE = "Team handbook"
DESC = "How we work together"
META = {"width": 640, "height": 320}
INFO = {"title": TITLE, "description": DESC, "thumbnail": IMG, "thumbnail_meta": META}
PREVIEW = {"previewurl": IMG, "title": TITLE, "description": DESC}
CHAT = "chat-draft-1"
LINK = {"@type": "http://schema.skype.com/HyperLink", "itemid": "0", "url": URL,
        "previewenabled": True, "preview": PREVIEW}
ESCAPED = URL.replace("&", "&amp;")
HTML = f'<p><a href="{ESCAPED}">{ESCAPED}</a></p>'


def digest(value):
    return hashlib.sha256(value.encode()).hexdigest()


def tap(t, key):
    return {"t": t, "type": "tap", "key": key, "wait_s": 8}


def paste(url=URL):
    return [{"t": 1.0, "type": "click", "key": "composer", "wait_s": 8}, {"t": 1.4, "paste": url}]


def run(name, actions, received=None, responses=None, opened=None, own=False):
    with tempfile.TemporaryDirectory() as tmp:
        syn, cache = pathlib.Path(tmp) / "server", pathlib.Path(tmp) / "cache"
        cache.mkdir()
        harness.seed(syn, cache)
        if received:
            src = syn / "messages" / f"{CHAT}.json"
            message, = json.loads(src.read_text())
            message.update(html=HTML, properties=json.dumps(received), links=[{"url": URL, "text": URL}])
            if own:
                message.update(sender_name="Synthetic User", sender_id="8:orgid:synthetic-account")
            src.write_text(json.dumps([message]))
            local = cache / f"chat-{digest(CHAT)}.json"
            local.write_text(json.dumps({**json.loads(local.read_text()), "payload": [message]}))
        data = {"regionGtms": {"urlpV2": BASE, "urlp": "https://unused.invalid"},
                "responses": responses if responses is not None else {URL: {"urlInfo": INFO}}, "images": {IMG + "&v=1": True}}
        (syn / "previews.json").write_text(json.dumps(data))
        shutil.copyfile("apps/desktop/assets/teams-inline.png", syn / "preview.png")
        external = OUT / f"{name}.open.jsonl"
        external.write_text("")
        os.environ["HARNESS_OPEN_EXTERNAL_LOG"] = str(external)
        wire = OUT / f"{name}.jsonl"
        wire.write_text("")
        steps = [*actions, {"t": max((a["t"] for a in actions), default=1) + 1.7, "type": "mark", "name": name}]
        tree = harness.run_case(name, steps, syn, cache, wire)
        events = [json.loads(line) for line in wire.read_text().splitlines()]
        events = [e for e in events if e.get("type") not in ("chat_settings", "reaction_window")]
        opens = [json.loads(line) for line in external.read_text().splitlines()]
        assert [(e["kind"], e["url"]) for e in opens] == ([("openExternal", opened)] if opened else []), opens
        return tree, events


def requests(events, urls, image):
    reads = []
    for e in events:
        if "type" not in e or e["type"] == "edit":
            continue
        assert e["type"] in ("media_discovery", "url_preview", "preview_image"), e
        reads.append(e["type"])
        if e["type"] == "media_discovery":
            assert e == {"type": "media_discovery", "method": "POST", "url": "https://teams.microsoft.com/api/authsvc/v1.0/authz"}
        elif e["type"] == "url_preview":
            url = urls[reads.count("url_preview") - 1]
            assert e["method"] == "GET" and e["url"] == BASE + "/v1/url/richInfo?url=" + quote(url, safe="~!*'()"), e
            h = e["headers"]
            assert h["Content-Type"] == "application/x-www-form-urlencoded" and h["x-ms-client-type"] == "desktop"
            assert h["RequestId"] == h["CorrelationId"] == h["TransactionId"]
            assert uuid.UUID(h["RequestId"]).version == uuid.UUID(h["x-ms-session-id"]).version == 4
        else:
            assert e["method"] == "GET" and e["url"] == IMG + "&v=1" and e["headers"]["Accept"] == "*/*", e
    assert reads == ["media_discovery", "url_preview"] * len(urls) + (["preview_image"] if image else []), events
    return [e for e in events if "type" not in e or e["type"] == "edit"]


def assert_card(tree, compose):
    keys = harness.keys_of(tree)
    assert "teams-preview-thumbnail" in keys, keys
    assert ("teams-compose-preview" in keys) == compose
    assert ("teams-remove-preview" in keys) == compose
    assert sum(k.startswith("teams-link-card-") for k in keys) == (0 if compose else 1)
    body = harness.all_text(tree)
    for part in (TITLE, DESC, "guide.example.org"):
        assert part in body, (part, body)


def assert_send(event, links):
    assert event["chat"] == CHAT and event["messageType"] == "RichText/Html" and event["content"] == HTML, event
    assert event["text"] == URL and json.loads(event["links"]) == links, event


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    harness.OUT = OUT
    tree, events = run("typed", [paste()[0], {"t": 1.3, "type": "type", "text": URL, "every": 0.014}])
    assert_card(tree, True)
    assert not requests(events, [URL], True)
    print("PASS typed link resolves once and displays title, site, description and thumbnail", flush=True)

    tree, events = run("paste-send", [*paste(), tap(3.2, "submit")])
    assert_card(tree, False)
    event, = requests(events, [URL], True)
    assert_send(event, [LINK])
    print("PASS pasted link sends original URL, escaped HTML and exact stringified HyperLink metadata", flush=True)

    tree, events = run("multiple", [*paste(f"Read ({URL}) and {OTHER}."), tap(3.2, "submit")])
    assert_card(tree, False)
    event, = requests(events, [URL], True)
    assert event["content"] == f'<p>Read (<a href="{ESCAPED}">{ESCAPED}</a>) and <a href="{OTHER}">{OTHER}</a>.</p>', event
    assert json.loads(event["links"]) == [LINK]
    print("PASS both URLs are clickable but only the first is previewed", flush=True)

    tree, events = run("quick-send", [*paste(), tap(1.6, "submit")])
    event, = requests(events, [URL], True)
    assert_send(event, [LINK])
    assert_card(tree, False)
    print("PASS sending before debounce still produces one preview", flush=True)

    removed = {**LINK, "previewenabled": False}
    tree, events = run("remove", [*paste(), tap(2.8, "teams-remove-preview"),
        tap(3.3, "ib-ses_teams" + digest("chat-draft-2")[:24]), tap(4.1, "ib-ses_teams" + digest(CHAT)[:24]), tap(5, "submit")])
    event, = requests(events, [URL], True)
    assert_send(event, [removed])
    assert TITLE not in harness.all_text(tree) and not any(k.startswith("teams-link-card-") for k in harness.keys_of(tree))
    print("PASS removal survives chat switches and leaves the clickable link without a card", flush=True)

    mid = "msg_teams" + digest(CHAT + "\nm1")[:24]
    legacy = {"links": json.dumps([LINK])}
    modern = {"links": json.dumps([removed]), "urlpreviews": json.dumps([{"value": {"url": URL, **INFO}}])}
    for name, props in [("received-links", legacy), ("received-urlpreviews", modern)]:
        tree, events = run(name, [tap(2, f"teams-link-card-{mid}-0")], props, opened=URL)
        assert_card(tree, False)
        assert not requests(events, [], True)
        print(f"PASS {name} opens the exact web URL without refetching metadata", flush=True)

    tree, events = run("received-removed", [], {"links": json.dumps([removed])})
    assert not requests(events, [], False)
    assert TITLE not in harness.all_text(tree) and not any(k.startswith("teams-link-card-") for k in harness.keys_of(tree))
    print("PASS a disabled received preview stays hidden without fetching the thumbnail", flush=True)

    tree, events = run("replaced", [*paste(), {"t": 2.1, "type": "key", "name": "a", "cmd": True},
        {"t": 2.3, "paste": OTHER}, tap(4.0, "submit")], responses={URL: {"urlInfo": INFO, "delay": 1800},
        OTHER: {"urlInfo": {"title": "Meeting notes", "description": "Weekly sync"}}})
    event, = requests(events, [URL, OTHER], False)
    assert json.loads(event["links"]) == [{**LINK, "url": OTHER, "preview": {"title": "Meeting notes", "previewurl": "", "description": "Weekly sync"}}]
    assert "Meeting notes" in harness.all_text(tree) and TITLE not in harness.all_text(tree)
    print("PASS delayed stale response cannot replace the current preview", flush=True)

    tree, events = run("unavailable", [*paste(), tap(2.8, "submit")], responses={})
    event, = requests(events, [URL], False)
    assert_send(event, [])
    assert not any(k.startswith("teams-link-card-") for k in harness.keys_of(tree))
    print("PASS unavailable metadata sends the link without a card", flush=True)

    bad = {**LINK, "preview": {**PREVIEW, "previewurl": "https://example.org/track.png"}}
    tree, events = run("image-origin", [], {"links": json.dumps([bad])})
    assert TITLE in harness.all_text(tree) and "teams-preview-thumbnail" not in harness.keys_of(tree) and not requests(events, [], False)
    tree, events = run("blocked", [], {"links": json.dumps([{**LINK, "url": "file:///tmp/example"}])})
    assert TITLE not in harness.all_text(tree) and not requests(events, [], False)
    print("PASS non-web targets and untrusted thumbnail origins are not fetched", flush=True)

    tree, events = run("edit", [tap(1.3, "teams-menu-" + mid), tap(1.8, "popup-item-edit"),
        tap(2.5, "teams-remove-preview"), tap(3.2, "submit")], legacy, own=True)
    event, = requests(events, [], True)
    assert event["type"] == "edit" and event["messageId"] == "m1"
    assert_send(event, [removed])
    assert TITLE not in harness.all_text(tree)
    print("PASS editing can remove the stored card without losing the link", flush=True)


if __name__ == "__main__":
    main()
