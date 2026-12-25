#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import plistlib
import shutil
import subprocess
import sys
import tempfile
from urllib.parse import quote

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("DEEP_LINKS_PROOF_OUT", "target/deep-links-proof"))
ROOT = pathlib.Path(__file__).resolve().parents[1]
SCHEMES = ROOT / "scripts" / "openteams_url_schemes.py"
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"
SAM = "8:orgid:00000000-0000-0000-0000-0000000000c1"
HOST = "https://teams.microsoft.com"
CSA = "https://teams.cloud.microsoft/api/csa/synthetic"
START = "19:startup@thread.v2"
CATALOG = "19:linked@thread.v2"
KNOWN = "19:offline@thread.v2"
MISSING = "19:gone@thread.v2"
MID = "1765500000100"
CONTEXT = quote('{"contextType":"chat"}', safe="-._~")
TEAM = "00000000-0000-0000-0000-0000000000d1"
CHANNEL = "19:channel@thread.tacv2"


def esc(text):
    return quote(text, safe="-._~")


def message(chat_id, msg_id, html, at):
    return {
        "id": msg_id,
        "chat_id": chat_id,
        "sender_name": "Sam Sample",
        "sender_id": SAM,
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


def chat(chat_id, title, at):
    return {
        "id": chat_id,
        "title": title,
        "preview": "Deep link target",
        "unread": False,
        "unread_count": 0,
        "ts": at,
        "folder_id": None,
        "members": [{"id": ACCOUNT, "name": "Synthetic User"}, {"id": SAM, "name": "Sam Sample"}],
        "muted": False,
        "pinned": False,
        "thread_type": "chat",
        "team_name": "",
        "last_id": MID,
        "last_sender": "Sam Sample",
    }


def envelope(payload):
    return {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}


def seed(syn, cache):
    syn.mkdir(parents=True, exist_ok=True)
    (syn / "messages").mkdir(exist_ok=True)
    cache.mkdir(parents=True, exist_ok=True)
    (cache / "images").mkdir(exist_ok=True)
    startup = chat(START, "Startup Chat", "2026-12-13T09:00:00Z")
    catalog = chat(CATALOG, "Catalog Chat", "2026-12-13T09:01:00Z")
    known = chat(KNOWN, "Offline Chat", "2026-12-13T09:02:00Z")
    startup_msgs = [message(START, "1765500000001", "<p>Startup note</p>", "2026-12-13T09:00:00Z")]
    catalog_msgs = [message(CATALOG, "1765500000002", "<p>Catalog note</p>", "2026-12-13T09:01:00Z")]
    known_msgs = [message(KNOWN, "1765500000003", "<p>Offline note</p>", "2026-12-13T09:02:00Z")]
    (syn / "chats.json").write_text(json.dumps([startup, catalog, known]))
    (syn / "folders.json").write_text(json.dumps([]))
    (syn / "messages" / f"{START}.json").write_text(json.dumps(startup_msgs))
    (syn / "messages" / f"{CATALOG}.json").write_text(json.dumps(catalog_msgs))
    (syn / "messages" / f"{KNOWN}.json").write_text(json.dumps(known_msgs))
    (syn / "graph-teams.json").write_text(json.dumps({"status": 200, "body": {"value": [{"id": TEAM, "displayName": "Deep Team"}]}}))
    (syn / f"graph-channels-{TEAM}.json").write_text(json.dumps({"status": 200, "body": {"value": [{"id": CHANNEL, "displayName": "General"}]}}))
    (syn / f"graph-posts-{CHANNEL}.json").write_text(json.dumps({"status": 200, "body": {"value": [{"id": "ch-post", "from": {"user": {"displayName": "Sam Sample"}}, "body": {"contentType": "html", "content": "<p>Channel note</p>"}, "createdDateTime": "2026-12-13T09:03:00Z", "replies": []}]}}))
    (syn / "search-target.json").write_text(json.dumps({"message": {
        "id": MID,
        "content": "<p>Linked message body</p>",
        "imDisplayName": "Sam Sample",
        "from": SAM,
        "originalArrivalTime": "2026-12-13T08:05:00Z",
        "messageType": "RichText/Html",
        "properties": {},
    }}))
    cached = lambda payload: json.dumps(envelope(payload))
    (cache / "chats.json").write_text(cached([startup, known]))
    (cache / "folders.json").write_text(cached([]))
    for chat_id, msgs in ((START, startup_msgs), (KNOWN, known_msgs)):
        (cache / ("chat-" + hashlib.sha256(chat_id.encode()).hexdigest() + ".json")).write_text(cached(msgs))


def sid(chat_id):
    return "ses_teams" + hashlib.sha256(chat_id.encode()).hexdigest()[:24]


def row(chat_id, msg_id):
    return "msg_teams" + hashlib.sha256(f"{chat_id}\n{msg_id}".encode()).hexdigest()[:24]


def message_link(chat_id, msg_id, context=True):
    url = f"{HOST}/l/message/{esc(chat_id)}/{esc(msg_id)}"
    return f"{url}?context={CONTEXT}" if context else url


def chat_link(chat_id):
    return f"{HOST}/l/chat/{esc(chat_id)}/conversations"


def run_case(name, actions, syn, cache, outbound):
    shutil.rmtree(syn, ignore_errors=True)
    shutil.rmtree(cache, ignore_errors=True)
    seed(syn, cache)
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        home, dirs = root / "home", root / "dirs"
        home.mkdir()
        dirs.mkdir()
        script = root / f"{name}.json"
        script.write_text(json.dumps(actions))
        outbound.write_text("")
        external = OUT / f"{name}.external.jsonl"
        external.write_text("")
        env = os.environ.copy()
        env["HOME"] = str(home)
        env["RUNE_DIRS_ROOT"] = str(dirs)
        env["OPENTEAMS_RUNE_CACHE_DIR"] = str(cache)
        env["OPENTEAMS_RUNE_SYNTHETIC_TEAMS"] = str(syn)
        env["OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND"] = str(outbound)
        env["OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS"] = "50"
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
        return json.loads(tree.read_text()), res.stderr


def keys_of(tree):
    return {e.get("key") for e in tree.get("elements", []) if e.get("key")}


def all_text(tree):
    return " ".join((e.get("text") or "") for e in tree.get("elements", []))


def requests(wire):
    if not wire.exists():
        return []
    return [entry for entry in map(json.loads, [line for line in wire.read_text().splitlines() if line.strip()])]


def loads(wire):
    return [entry for entry in requests(wire) if entry.get("type") == "search_target"]


def opens(name):
    path = OUT / f"{name}.external.jsonl"
    if not path.exists():
        return []
    return [{"kind": row.get("kind"), "url": row.get("url")} for row in map(json.loads, [line for line in path.read_text().splitlines() if line.strip()])]


def plist_case(tmp):
    app = tmp / "OpenTeams Rune.app"
    (app / "Contents").mkdir(parents=True)
    info = app / "Contents" / "Info.plist"
    original = {
        "CFBundleName": "OpenTeams Rune",
        "CFBundleIdentifier": "dev.openteams.rune",
        "LSMinimumSystemVersion": "12.0",
        "NSAppTransportSecurity": {"NSAllowsArbitraryLoads": False, "NSAllowsLocalNetworking": True},
        "CFBundleURLTypes": [
            {"CFBundleURLName": "already.there", "CFBundleTypeRole": "Viewer",
             "CFBundleURLSchemes": ["opencode", "opencode-rune"]},
        ],
    }
    info.write_bytes(plistlib.dumps(original, fmt=plistlib.FMT_XML, sort_keys=False))
    run = lambda *args: subprocess.run([sys.executable, str(SCHEMES), *args], text=True, capture_output=True)
    first = run(str(app))
    assert first.returncode == 0, first.stderr
    after = plistlib.loads(info.read_bytes())
    for key in ("CFBundleName", "CFBundleIdentifier", "LSMinimumSystemVersion", "NSAppTransportSecurity"):
        assert after[key] == original[key], f"{key} changed: {after[key]!r}"
    assert after["CFBundleURLTypes"][0] == original["CFBundleURLTypes"][0], after["CFBundleURLTypes"][0]
    ours = [entry for entry in after["CFBundleURLTypes"]
            if "openteams-rune" in entry.get("CFBundleURLSchemes", []) or "msteams" in entry.get("CFBundleURLSchemes", [])]
    assert len(ours) == 1, after["CFBundleURLTypes"]
    assert ours[0]["CFBundleURLSchemes"] == ["openteams-rune", "msteams"], ours[0]
    assert "added URL schemes openteams-rune, msteams" in first.stdout, first.stdout
    written = info.read_bytes()
    second = run(str(app))
    assert second.returncode == 0, second.stderr
    assert info.read_bytes() == written, "a second run must leave the plist byte for byte identical"
    assert "already present" in second.stdout, second.stdout
    assert run("--check", str(app)).returncode == 0
    third = run(str(info))
    assert third.returncode == 0 and info.read_bytes() == written, third.stdout
    print("PASS the plist step adds openteams-rune and msteams once, keeps every other key and scheme, and reruns clean")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn, cache = tmp / "syn", tmp / "cache"
        wire = tmp / "outbound.jsonl"
        seed(syn, cache)
        plist_case(tmp)

        start_row = row(START, "1765500000001")

        tree, _ = run_case("01-startup", [{"t": 0.8, "type": "mark", "name": "startup"}], syn, cache, wire)
        keys = keys_of(tree)
        assert f"teams-menu-{start_row}" in keys, sorted(k for k in keys if k.startswith("teams-menu-"))
        assert loads(wire) == [], loads(wire)
        print("PASS the startup chat renders and loads no message")

        link = chat_link(KNOWN)
        tree, err = run_case("02-chat-known-session", [
            {"t": 0.3, "open_url": link},
            {"t": 2.2, "type": "mark", "name": "opened"},
        ], syn, cache, wire)
        keys = keys_of(tree)
        assert f"teams-menu-{row(KNOWN, '1765500000003')}" in keys, sorted(k for k in keys if k.startswith("teams-menu-"))
        assert f"teams-menu-{start_row}" not in keys, "the startup chat should no longer be on screen"
        assert "Offline note" in all_text(tree)
        assert loads(wire) == [], loads(wire)
        assert "ignored a link it doesn't open" not in err, err[-400:]
        print(f"PASS {link} opens the known session and shows its history")

        link = chat_link(CATALOG)
        tree, err = run_case("03-chat-catalog", [
            {"t": 0.3, "open_url": link},
            {"t": 2.5, "type": "mark", "name": "opened"},
        ], syn, cache, wire)
        keys = keys_of(tree)
        assert f"teams-menu-{row(CATALOG, '1765500000002')}" in keys, sorted(k for k in keys if k.startswith("teams-menu-"))
        assert "Catalog note" in all_text(tree), all_text(tree)[:400]
        assert loads(wire) == [], loads(wire)
        assert "ignored a link it doesn't open" not in err, err[-400:]
        print(f"PASS {link} opens the catalog chat and shows its history")

        target = message_link(CATALOG, MID)
        tree, _ = run_case("04-message-https", [
            {"t": 0.3, "open_url": target},
            {"t": 2.5, "type": "mark", "name": "revealed"},
        ], syn, cache, wire)
        keys, text = keys_of(tree), all_text(tree)
        expected = {"type": "search_target", "method": "GET", "url": f"{CSA}/api/v1/chats/{esc(CATALOG)}/messages/{MID}"}
        assert loads(wire) == [expected], loads(wire)
        assert "Linked message body" in text, text[:400]
        assert f"teams-search-highlight-{row(CATALOG, MID)}" in keys, sorted(k for k in keys if "highlight" in k)
        assert f"teams-menu-{start_row}" not in keys
        print(f"PASS {target} loads the one message with GET {expected['url']} and reveals it")

        for name, spelling in (("05-message-msteams", f"msteams:/l/message/{esc(CATALOG)}/{MID}?context={CONTEXT}"),
                               ("06-message-msteams-authority", f"msteams://l/message/{esc(CATALOG)}/{MID}?context={CONTEXT}")):
            tree, err = run_case(name, [
                {"t": 0.3, "open_url": spelling},
                {"t": 2.5, "type": "mark", "name": "revealed"},
            ], syn, cache, wire)
            keys = keys_of(tree)
            assert loads(wire) == [expected], loads(wire)
            assert f"teams-search-highlight-{row(CATALOG, MID)}" in keys, sorted(k for k in keys if "highlight" in k)
            print(f"PASS {spelling} is read as the same message link")

        channel_link = f"{HOST}/l/channel/{esc(CHANNEL)}/General?groupId={TEAM}"
        tree, err = run_case("07-channel-open", [
            {"t": 0.3, "open_url": channel_link},
            {"t": 2.4, "type": "mark", "name": "channel-opened"},
        ], syn, cache, wire)
        keys = keys_of(tree)
        assert loads(wire) == [], loads(wire)
        assert "teams-channel-dialog" in keys, sorted(k for k in keys if "channel" in k)
        assert any(e.get("key") == "teams-channel-title" and e.get("text") == "General" for e in tree["elements"])
        assert "Channel note" in all_text(tree), all_text(tree)[:400]
        assert f"teams-menu-{start_row}" in keys, "the channel view must leave the open chat alone"
        assert "ignored a link it doesn't open" not in err, err[-400:]
        print(f"PASS {channel_link} opens the channel view")

        bare = message_link(CATALOG, MID, context=False)
        tree, err = run_case("08-message-without-context", [
            {"t": 0.3, "open_url": bare},
            {"t": 1.6, "type": "mark", "name": "ignored"},
        ], syn, cache, wire)
        assert loads(wire) == [], loads(wire)
        assert f"teams-menu-{start_row}" in keys_of(tree)
        assert "ignored a link it doesn't open" in err, err[-400:]
        print(f"PASS {bare} has no chat context, so nothing is loaded")

        tree, err = run_case("09-chat-unknown-bounded", [
            {"t": 0.3, "open_url": chat_link(MISSING)},
            {"t": 11.8, "type": "mark", "name": "timed-out"},
        ], syn, cache, wire)
        text, keys = all_text(tree), keys_of(tree)
        assert "Could not open this chat." in text, text[:400]
        assert f"teams-menu-{start_row}" in keys, "the open chat stays on screen while the link fails"
        assert loads(wire) == [], loads(wire)
        print("PASS a chat Teams never lists fails with a toast after the bounded wait")

        thread = "19:meeting_synthetic@thread.v2"
        context = quote('{"Tid":"synthetic"}', safe="-._~")
        join = f"{HOST}/l/meetup-join/{esc(thread)}/0?context={context}"
        tree, err = run_case("10-meeting-join-ask", [
            {"t": 0.3, "open_url": join},
            {"t": 1.1, "type": "mark", "name": "asking"},
        ], syn, cache, wire)
        keys = keys_of(tree)
        by_key = {e.get("key"): e.get("text") for e in tree["elements"] if e.get("key")}
        assert "teams-link-dialog" in keys and by_key.get("teams-link-destination") == "Meeting join", by_key
        assert by_key.get("teams-link-url") == join, by_key
        assert opens("10-meeting-join-ask") == [], opens("10-meeting-join-ask")
        assert f"teams-menu-{start_row}" in keys
        assert "ignored a link it doesn't open" not in err, err[-400:]
        print("PASS a meeting join link shows its typed destination and canonical URL before opening")

        tree, err = run_case("11-meeting-join-cancel", [
            {"t": 0.3, "open_url": join},
            {"t": 1.0, "type": "tap", "key": "teams-link-cancel", "wait_s": 10},
            {"t": 1.8, "type": "mark", "name": "cancelled"},
        ], syn, cache, wire)
        keys = keys_of(tree)
        assert "teams-link-dialog" not in keys and f"teams-menu-{start_row}" in keys, keys
        assert opens("11-meeting-join-cancel") == [], opens("11-meeting-join-cancel")
        print("PASS cancelling the handoff leaves the active chat unchanged")

        tree, err = run_case("12-meeting-join-open", [
            {"t": 0.3, "open_url": join},
            {"t": 1.0, "type": "tap", "key": "teams-link-open", "wait_s": 10},
            {"t": 1.9, "type": "mark", "name": "opened"},
        ], syn, cache, wire)
        keys = keys_of(tree)
        assert "teams-link-dialog" not in keys and f"teams-menu-{start_row}" in keys, keys
        assert opens("12-meeting-join-open") == [{"kind": "openExternal", "url": join}], opens("12-meeting-join-open")
        assert "ignored a link it doesn't open" not in err, err[-400:]
        print("PASS confirming a meeting join link opens its canonical Teams HTTPS URL")

        msteams_join = f"msteams:/l/meetup-join/{esc(thread)}/0?context={context}"
        tree, err = run_case("13-meeting-join-msteams", [
            {"t": 0.3, "open_url": msteams_join},
            {"t": 1.0, "type": "tap", "key": "teams-link-open", "wait_s": 10},
            {"t": 1.9, "type": "mark", "name": "opened"},
        ], syn, cache, wire)
        assert opens("13-meeting-join-msteams") == [{"kind": "openExternal", "url": join}], opens("13-meeting-join-msteams")
        print("PASS msteams meeting join links hand off to the canonical HTTPS URL")

        create = f"{HOST}/l/meeting/new?subject={quote('Launch plan', safe='-._~')}"
        tree, err = run_case("14-meeting-create-ask", [
            {"t": 0.3, "open_url": create},
            {"t": 1.1, "type": "mark", "name": "asking"},
        ], syn, cache, wire)
        by_key = {e.get("key"): e.get("text") for e in tree["elements"] if e.get("key")}
        assert by_key.get("teams-link-destination") == "Meeting creation" and by_key.get("teams-link-url") == create, by_key
        assert opens("14-meeting-create-ask") == []
        print("PASS a meeting creation link is typed and shows its canonical URL")

        tree, err = run_case("15-meeting-create-open", [
            {"t": 0.3, "open_url": create},
            {"t": 1.0, "type": "tap", "key": "teams-link-open", "wait_s": 10},
            {"t": 1.9, "type": "mark", "name": "opened"},
        ], syn, cache, wire)
        assert opens("15-meeting-create-open") == [{"kind": "openExternal", "url": create}], opens("15-meeting-create-open")
        print("PASS confirming a meeting creation link opens the Teams HTTPS URL")

        app_id = "00000000-0000-0000-0000-0000000000e1"
        app_link = f"{HOST}/l/app/{app_id}"
        tree, err = run_case("16-app-ask", [
            {"t": 0.3, "open_url": f"msteams://teams.microsoft.com/l/app/{app_id}"},
            {"t": 1.1, "type": "mark", "name": "asking"},
        ], syn, cache, wire)
        by_key = {e.get("key"): e.get("text") for e in tree["elements"] if e.get("key")}
        assert by_key.get("teams-link-destination") == "App link" and by_key.get("teams-link-url") == app_link, by_key
        assert opens("16-app-ask") == []
        assert "ignored a link it doesn't open" not in err, err[-400:]
        print("PASS an app deep link shows its typed destination before opening")

        entity = f"{HOST}/l/entity/{app_id}/{esc('tab/board')}?webUrl={esc('https://example.test/doc')}"
        tree, err = run_case("17-entity-ask", [
            {"t": 0.3, "open_url": entity},
            {"t": 1.1, "type": "mark", "name": "asking"},
        ], syn, cache, wire)
        by_key = {e.get("key"): e.get("text") for e in tree["elements"] if e.get("key")}
        assert by_key.get("teams-link-destination") == "Entity link" and by_key.get("teams-link-url") == entity, by_key
        assert opens("17-entity-ask") == []
        print("PASS an entity deep link is typed and shows only the canonical Teams URL")

        tree, err = run_case("18-entity-open", [
            {"t": 0.3, "open_url": entity},
            {"t": 1.0, "type": "tap", "key": "teams-link-open", "wait_s": 10},
            {"t": 1.9, "type": "mark", "name": "opened"},
        ], syn, cache, wire)
        assert opens("18-entity-open") == [{"kind": "openExternal", "url": entity}], opens("18-entity-open")
        print("PASS confirming an entity link opens the canonical Teams URL")

        for name, bad in (
            ("19-bad-origin", "https://teams.evil.test/l/meeting/new"),
            ("20-bad-encoding", f"{HOST}/l/meetup-join/19%3Ameeting%ZZ/0"),
            ("21-nested-url", f"msteams:https://teams.microsoft.com/l/app/{app_id}"),
        ):
            tree, err = run_case(name, [
                {"t": 0.3, "open_url": bad},
                {"t": 1.4, "type": "mark", "name": "ignored"},
            ], syn, cache, wire)
            keys = keys_of(tree)
            assert "teams-link-dialog" not in keys and f"teams-menu-{start_row}" in keys, keys
            assert opens(name) == [] and "ignored a link it doesn't open" in err, (opens(name), err[-400:])
        print("PASS invalid origins, encodings and nested URLs never show a handoff")

    print("ALL DEEP LINK E2E CHECKS PASSED (21/21)")


if __name__ == "__main__":
    main()
