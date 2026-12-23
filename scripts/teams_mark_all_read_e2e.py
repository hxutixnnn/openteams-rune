#!/usr/bin/env python3
import datetime
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from teams_pin_fixtures import BASE, alerts, favorites, result, sid, store

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("MARK_ALL_READ_PROOF_OUT", "target/mark-all-read-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"
ALPHA = "chat-maar-1"
BETA = "chat-maar-2"
GAMMA = "chat-maar-3"
QUIET = "chat-maar-4"
ALPHA_AT = "2026-12-13T09:10:00Z"
BETA_AT = "2026-12-13T09:05:00Z"
BETA_CLIENT = "5f1c_1702468200123"
FAILED = "We couldn't mark all as read."


def at_ms(iso):
    return int(datetime.datetime.fromisoformat(iso.replace("Z", "+00:00")).timestamp() * 1000)


def op_name(chat):
    return "mark-all-read-" + hashlib.sha256(chat.encode()).hexdigest()[:12]


def horizon_url(chat):
    return BASE + f"users/ME/conversations/{chat}/properties?name=consumptionhorizon"


def message(chat, mid, arrival, text, client=None):
    return {
        "id": mid,
        "chat_id": chat,
        "sender_name": "Sam Sample",
        "sender_id": "8:orgid:sam-1",
        "html": f"<p>{text}</p>",
        "arrival": arrival,
        "client_message_id": client,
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


def chat(cid, title, unread, count, arrival, last):
    return {
        "id": cid,
        "title": title,
        "preview": title + " preview",
        "unread": unread,
        "unread_count": count,
        "ts": arrival,
        "folder_id": None,
        "members": [
            {"id": ACCOUNT, "name": "Synthetic User"},
            {"id": "8:orgid:sam-1", "name": "Sam Sample"},
        ],
        "muted": False,
        "pinned": False,
        "thread_type": "chat",
        "team_name": "",
        "last_id": last,
        "last_sender": "Sam Sample",
    }


def seed(syn, cache, unread=True, beta_status=200):
    syn.mkdir(parents=True, exist_ok=True)
    cache.mkdir(parents=True, exist_ok=True)
    (syn / "messages").mkdir(exist_ok=True)
    favorites(syn, [])
    alerts(syn, [])
    result(syn, op_name(ALPHA), {})
    result(syn, op_name(BETA), {}, beta_status)
    chats = [
        chat(ALPHA, "Alpha Standup", unread, 9, ALPHA_AT, "1702468200000"),
        chat(BETA, "Beta Design", unread, 1, BETA_AT, "m2"),
        chat(GAMMA, "Gamma Read", False, 0, BETA_AT, "m3"),
        chat(QUIET, "Quiet Empty", unread, 3, BETA_AT, "missing"),
    ]
    msgs = {
        ALPHA: [message(ALPHA, "1702468200000", ALPHA_AT, "Morning sync notes")],
        BETA: [message(BETA, "m2", BETA_AT, "Updated mockups ready", BETA_CLIENT)],
        GAMMA: [message(GAMMA, "m3", BETA_AT, "Already read")],
    }
    store(syn / "chats.json", chats)
    store(syn / "folders.json", [])
    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    for cid, items in msgs.items():
        store(syn / "messages" / f"{cid}.json", items)
        name = "chat-" + hashlib.sha256(cid.encode()).hexdigest() + ".json"
        store(cache / name, envelope(items))
    store(cache / "chats.json", envelope(chats))
    store(cache / "folders.json", envelope([]))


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


def keys_of(tree):
    return {e.get("key") for e in tree.get("elements", []) if e.get("key")}


def all_text(tree):
    return " ".join((e.get("text") or "") for e in tree.get("elements", []))


def badges(keys, *chats):
    return {f"teams-unread-badge-{sid(c)}" for c in chats if f"teams-unread-badge-{sid(c)}" in keys}


def read_requests(outbound, *chats):
    names = {op_name(c): c for c in chats}
    out = []
    for line in outbound.read_text().splitlines():
        row = json.loads(line)
        if row.get("type") in names:
            out.append((names[row["type"]], row))
    return out


def cached_chats(cache):
    return {entry["id"]: entry for entry in json.loads((cache / "chats.json").read_text())["payload"]}


def check_read(mark, cid, arrival, client):
    assert mark["method"] == "PUT", mark
    assert mark["url"] == horizon_url(cid), mark
    assert mark["chat"] == cid, mark
    assert mark["headers"]["Accept"] == "application/json", mark
    assert mark["headers"]["X-MS-Migration"] == "True", mark
    assert mark["headers"]["X-Ms-Test-User"] == "False", mark
    assert mark["headers"]["content-type"] == "application/json", mark
    parts = mark["body"]["consumptionhorizon"].split(";")
    assert len(parts) == 3, mark
    assert parts[0] == str(at_ms(arrival)), mark
    assert parts[1].isdigit() and int(parts[1]) > 0, mark
    assert parts[2] == client, mark


def tap_mark_all():
    return [
        {"t": 0.5, "type": "tap", "key": "teams-mark-all-read", "wait_s": 10},
        {"t": 1.2, "type": "mark", "name": "marked"},
    ]


def open_settings():
    return [
        {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
        {"t": 0.9, "type": "type", "text": "/settings"},
        {"t": 1.5, "type": "key", "name": "Enter"},
    ]


def case_initial():
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
        seed(syn, cache)
        outbound.write_text("")
        tree = run_case("01-initial", [{"t": 1.2, "type": "mark", "name": "initial"}], syn, cache, outbound)
        keys, text = keys_of(tree), all_text(tree)
        assert badges(keys, ALPHA, BETA, QUIET) == {f"teams-unread-badge-{sid(c)}" for c in (ALPHA, BETA, QUIET)}, keys
        assert f"teams-unread-badge-{sid(GAMMA)}" not in keys, keys
        assert "teams-mark-all-read" in keys, sorted(k for k in keys if "mark" in k)
        assert "Mark all as read" in text and "Unread (3)" in text, text
        assert read_requests(outbound, ALPHA, BETA) == [], outbound.read_text()
        print("PASS initial: three unread rows, Mark all as read shown, no request yet")


def case_success():
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
        seed(syn, cache)
        outbound.write_text("")
        tree = run_case("02-mark-all-read", tap_mark_all(), syn, cache, outbound)
        keys, text = keys_of(tree), all_text(tree)
        sent = read_requests(outbound, ALPHA, BETA)
        assert [cid for cid, _ in sent] == [ALPHA, BETA], sent
        check_read(sent[0][1], ALPHA, ALPHA_AT, "0")
        check_read(sent[1][1], BETA, BETA_AT, "1702468200123")
        assert badges(keys, ALPHA, BETA) == set(), keys
        assert badges(keys, QUIET) == {f"teams-unread-badge-{sid(QUIET)}"}, keys
        assert FAILED in text and "Unread (1)" in text, text
        assert "teams-mark-all-read" in keys, keys
        print("PASS mark all as read: confirmed rows clear, the skipped row keeps its badge and raises a toast")


def case_failure():
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
        seed(syn, cache, beta_status=403)
        outbound.write_text("")
        tree = run_case("03-mark-all-read-failure", tap_mark_all(), syn, cache, outbound)
        keys, text = keys_of(tree), all_text(tree)
        sent = read_requests(outbound, ALPHA, BETA)
        assert [cid for cid, _ in sent] == [ALPHA, BETA], sent
        check_read(sent[0][1], ALPHA, ALPHA_AT, "0")
        check_read(sent[1][1], BETA, BETA_AT, "1702468200123")
        assert badges(keys, ALPHA) == set(), keys
        assert badges(keys, BETA, QUIET) == {f"teams-unread-badge-{sid(c)}" for c in (BETA, QUIET)}, keys
        assert FAILED in text and "Unread (2)" in text, text
        assert "teams-mark-all-read" in keys, keys
        print("PASS rejected row: only the confirmed row clears, rejected and unwritten rows keep badges")


def case_empty():
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
        seed(syn, cache)
        chats = json.loads((syn / "chats.json").read_text())
        for entry in chats:
            entry.update(unread=False, unread_count=0)
        store(syn / "chats.json", chats)
        store(cache / "chats.json", {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": chats})
        outbound.write_text("")
        tree = run_case("04-nothing-unread", [{"t": 1.2, "type": "mark", "name": "empty"}], syn, cache, outbound)
        keys, text = keys_of(tree), all_text(tree)
        assert badges(keys, ALPHA, BETA, GAMMA, QUIET) == set(), keys
        assert "teams-mark-all-read" not in keys, sorted(k for k in keys if "mark" in k)
        assert "Unread (" not in text, text
        assert read_requests(outbound, ALPHA, BETA) == [], outbound.read_text()
        print("PASS empty: no Mark all as read button and no request when nothing is unread")


def case_settings_row():
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
        seed(syn, cache)
        outbound.write_text("")
        tree = run_case("05-read-receipts-setting", open_settings() + [{"t": 2.6, "type": "mark", "name": "settings"}], syn, cache, outbound)
        keys, text = keys_of(tree), all_text(tree)
        assert "settings-page" in keys, sorted(k for k in keys if "settings" in k)
        assert "setting-settings-teams-read-receipts" in keys, sorted(k for k in keys if "receipt" in k)
        assert "teams-read-receipts-switch" in keys, sorted(k for k in keys if "receipt" in k)
        assert "Read receipts" in text, text
        assert read_requests(outbound, ALPHA, BETA) == [], outbound.read_text()
        print("PASS settings: the Teams Read receipts switch is on the General page")


def case_receipts_off():
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
        seed(syn, cache)
        outbound.write_text("")
        actions = open_settings() + [
            {"t": 2.4, "type": "tap", "key": "teams-read-receipts-switch", "wait_s": 10},
            {"t": 3.2, "type": "tap", "key": "settings-back", "wait_s": 10},
            {"t": 4.2, "type": "tap", "key": "teams-mark-all-read", "wait_s": 10},
            {"t": 5.2, "type": "mark", "name": "marked"},
        ]
        tree = run_case("06-read-receipts-off", actions, syn, cache, outbound)
        keys, text = keys_of(tree), all_text(tree)
        assert "settings-page" not in keys, sorted(k for k in keys if "settings" in k)
        assert read_requests(outbound, ALPHA, BETA) == [], outbound.read_text()
        assert badges(keys, ALPHA, BETA) == set(), keys
        assert badges(keys, QUIET) == {f"teams-unread-badge-{sid(QUIET)}"}, keys
        assert FAILED in text and "Unread (1)" in text, text
        stored = cached_chats(cache)
        for cid in (ALPHA, BETA):
            assert stored[cid]["unread"] is False, stored[cid]
            assert stored[cid]["unread_count"] == 0, stored[cid]
        assert stored[QUIET]["unread"] is True, stored[QUIET]
        print("PASS receipts off: confirmed rows clear locally with no consumption-horizon request")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    case_initial()
    case_success()
    case_failure()
    case_empty()
    case_settings_row()
    case_receipts_off()
    print("ALL MARK ALL AS READ E2E CHECKS PASSED (6/6)")


if __name__ == "__main__":
    main()
