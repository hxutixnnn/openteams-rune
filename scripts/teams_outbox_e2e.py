#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import struct
import subprocess
import sys
import tempfile
import zlib

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("OUTBOX_PROOF_OUT", "target/outbox-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"
CHAT = "chat-outbox-1"


def envelope(payload):
    return {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [{
        "id": CHAT,
        "title": "Outbox Proof Chat",
        "preview": "Ready when you are",
        "unread": False,
        "unread_count": 0,
        "ts": "2026-12-13T09:00:00Z",
        "folder_id": None,
        "members": [
            {"id": "synthetic-account", "name": "Synthetic User"},
            {"id": "8:orgid:sam-1", "name": "Sam Sample"},
        ],
        "muted": False,
        "pinned": False,
        "thread_type": "chat",
        "team_name": "",
        "last_id": "m1",
        "last_sender": "Sam Sample",
    }]
    messages = [{
        "id": "m1",
        "chat_id": CHAT,
        "sender_name": "Sam Sample",
        "sender_id": "8:orgid:sam-1",
        "html": "<p>Ready when you are</p>",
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
    }]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / f"{CHAT}.json").write_text(json.dumps(messages))
    name = "chat-" + hashlib.sha256(CHAT.encode()).hexdigest() + ".json"
    (cache_path / name).write_text(json.dumps(envelope(messages)))
    (cache_path / "chats.json").write_text(json.dumps(envelope(chats)))
    (cache_path / "folders.json").write_text(json.dumps(envelope([])))


def run_case(name, actions, syn, cache, outbound, extra_env=None):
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
        env.pop("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL", None)
        env.pop("OPENTEAMS_RUNE_SYNTHETIC_OUTBOX_BACKOFF_MS", None)
        env.update(extra_env or {})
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


def all_text(tree):
    return " ".join((e.get("text") or "") for e in tree.get("elements", []))


def outbox_records(cache):
    path = pathlib.Path(cache) / "outbox.json"
    if not path.exists():
        return []
    return json.loads(path.read_text())["payload"]


def sends(outbound):
    path = pathlib.Path(outbound)
    if not path.exists():
        return []
    lines = [json.loads(line) for line in path.read_text().splitlines() if line.strip()]
    return [record for record in lines if "type" not in record]


def send_actions(text):
    return [
        {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
        {"t": 0.9, "type": "type", "text": text},
        {"t": 2.3, "type": "tap", "key": "submit", "wait_s": 10},
    ]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn = tmp / "syn"
        cache = tmp / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        outbound = tmp / "outbound.jsonl"
        seed(syn, cache)

        pending = run_case(
            "01-pending",
            send_actions("Queued while offline") + [{"t": 3.3, "type": "mark", "name": "pending"}],
            syn,
            cache,
            outbound,
            {"OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL": "Teams HTTP 500|10",
             "OPENTEAMS_RUNE_SYNTHETIC_OUTBOX_BACKOFF_MS": "30000"},
        )
        txt_pending = all_text(pending)
        assert "Queued while offline" in txt_pending, f"Pending message missing from transcript:\n{txt_pending[:500]}"
        assert "Sending" in txt_pending, f"Expected a Sending receipt while retrying:\n{txt_pending[:500]}"
        records = outbox_records(cache)
        assert len(records) == 1, f"Expected one durable outbox record, got {records}"
        assert records[0]["text"] == "Queued while offline", records[0]
        assert records[0]["state"] == "sending" and records[0]["attempts"] >= 1, records[0]
        assert sends(outbound) == [], f"No send may reach the network while retrying: {sends(outbound)}"
        print("PASS a failed send stays in the durable outbox and shows a Sending receipt")

        (cache / "outbox.json").unlink()
        outbound.unlink()
        retried = run_case(
            "02-retry-delivers",
            send_actions("Delivered after retries") + [{"t": 4.0, "type": "mark", "name": "delivered"}],
            syn,
            cache,
            outbound,
            {"OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL": "Teams HTTP 500|2",
             "OPENTEAMS_RUNE_SYNTHETIC_OUTBOX_BACKOFF_MS": "100"},
        )
        txt_retried = all_text(retried)
        assert "Delivered after retries" in txt_retried, f"Delivered message missing:\n{txt_retried[:500]}"
        assert "Sending" not in txt_retried, f"Receipt should leave Sending once delivered:\n{txt_retried[:500]}"
        assert outbox_records(cache) == [], f"Delivered record must leave the outbox: {outbox_records(cache)}"
        delivered = sends(outbound)
        assert len(delivered) == 1 and delivered[0]["text"] == "Delivered after retries", delivered
        print("PASS transient failures retry with backoff until the message is delivered once")

        outbound.unlink()
        permanent = run_case(
            "03-permanent-failure",
            send_actions("Rejected forever") + [{"t": 3.3, "type": "mark", "name": "failed"}],
            syn,
            cache,
            outbound,
            {"OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL": "Teams HTTP 400"},
        )
        txt_permanent = all_text(permanent)
        assert "Failed" in txt_permanent, f"Expected a Failed receipt:\n{txt_permanent[:500]}"
        records = outbox_records(cache)
        assert len(records) == 1 and records[0]["state"] == "failed", records
        assert records[0]["last_error"] == "Teams HTTP 400", records[0]
        assert sends(outbound) == [], f"Permanent failures must not keep retrying: {sends(outbound)}"
        print("PASS a permanent 4xx marks the record failed and stops retrying")

        outbound.unlink()
        (cache / "outbox.json").write_text(json.dumps(envelope([{
            "id": "9876543210123456789",
            "chat_id": CHAT,
            "kind": "send",
            "message_id": "",
            "text": "Resumed after restart",
            "arrival": "2026-12-13T09:30:00Z",
            "reply": None,
            "mentions": [],
            "state": "sending",
            "attempts": 1,
            "last_error": "Teams HTTP 500",
            "created_at": 0,
        }])))
        queued = run_case(
            "04-restart-queued",
            [{"t": 2.0, "type": "mark", "name": "queued"}],
            syn,
            cache,
            outbound,
            {"OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL": "Teams HTTP 500|10",
             "OPENTEAMS_RUNE_SYNTHETIC_OUTBOX_BACKOFF_MS": "30000"},
        )
        txt_queued = all_text(queued)
        assert "Resumed after restart" in txt_queued, f"Restart should show the queued send:\n{txt_queued[:500]}"
        assert "Sending" in txt_queued, f"Queued send should show a Sending receipt:\n{txt_queued[:500]}"
        records = outbox_records(cache)
        assert len(records) == 1 and records[0]["state"] == "sending", records
        assert sends(outbound) == [], f"No send may reach the network while retrying: {sends(outbound)}"
        print("PASS a queued send survives a restart and shows as pending")

        outbound.unlink()
        resumed = run_case(
            "05-restart-resume",
            [{"t": 2.0, "type": "mark", "name": "resumed"}],
            syn,
            cache,
            outbound,
        )
        assert outbox_records(cache) == [], f"Resumed record must leave the outbox: {outbox_records(cache)}"
        resumed_sends = sends(outbound)
        assert len(resumed_sends) == 1 and resumed_sends[0]["text"] == "Resumed after restart", resumed_sends
        print("PASS a queued send delivers on the next launch")

        outbound.unlink(missing_ok=True)
        seed(syn, cache)
        cancel_id = "5555555555555555555"
        (cache / "outbox.json").write_text(json.dumps(envelope([{
            "id": cancel_id,
            "chat_id": CHAT,
            "kind": "send",
            "message_id": "",
            "text": "Cancelled while backing off",
            "arrival": "2026-12-13T09:30:00Z",
            "reply": None,
            "mentions": [],
            "state": "sending",
            "attempts": 0,
            "last_error": None,
            "created_at": 0,
            "client_id": "4444444444444444444",
        }])))
        cancel_key = f"{CHAT}\noutbox{cancel_id}".encode()
        cancel_mid = "msg_teams" + hashlib.sha256(cancel_key).hexdigest()[:24]
        cancelled = run_case(
            "06-cancel-during-backoff",
            [
                {"t": 1.5, "type": "mark", "name": "boot"},
                {"t": 2.0, "type": "tap", "key": f"teams-menu-{cancel_mid}", "wait_s": 10},
                {"t": 2.8, "type": "tap", "key": "popup-item-delete", "wait_s": 10},
                {"t": 7.0, "type": "mark", "name": "cancelled"},
            ],
            syn,
            cache,
            outbound,
            {"OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL": "Teams HTTP 500|1",
             "OPENTEAMS_RUNE_SYNTHETIC_OUTBOX_BACKOFF_MS": "25000"},
        )
        assert sends(outbound) == [], f"Cancelled send must never deliver: {sends(outbound)}"
        assert outbox_records(cache) == [], f"Cancelled record must leave the outbox: {outbox_records(cache)}"
        assert "Cancelled while backing off" not in all_text(cancelled)
        print("PASS deleting a pending send during backoff stops the worker from sending it")

        outbound.unlink(missing_ok=True)
        first = run_case(
            "07-repeat-first",
            send_actions("Same words twice") + [{"t": 4.0, "type": "mark", "name": "first"}],
            syn,
            cache,
            outbound,
            {"OPENTEAMS_RUNE_SYNTHETIC_OUTBOX_BACKOFF_MS": "100"},
        )
        first_sends = sends(outbound)
        assert len(first_sends) == 1 and first_sends[0]["text"] == "Same words twice", first_sends
        outbound_two = tmp / "outbound-two.jsonl"
        second = run_case(
            "07-repeat-second",
            send_actions("Same words twice") + [{"t": 4.0, "type": "mark", "name": "second"}],
            syn,
            cache,
            outbound_two,
            {"OPENTEAMS_RUNE_SYNTHETIC_OUTBOX_BACKOFF_MS": "100"},
        )
        second_sends = sends(outbound_two)
        assert len(second_sends) == 1 and second_sends[0]["text"] == "Same words twice", second_sends
        assert second_sends[0]["clientmessageid"] != first_sends[0]["clientmessageid"], (first_sends, second_sends)
        print("PASS intentional repeated text sends again under a distinct client ID")

        outbound.unlink(missing_ok=True)
        stable = run_case(
            "08-stable-client-id",
            send_actions("Stable identity") + [{"t": 4.0, "type": "mark", "name": "stable"}],
            syn,
            cache,
            outbound,
            {"OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL": "Teams HTTP 500|2",
             "OPENTEAMS_RUNE_SYNTHETIC_OUTBOX_BACKOFF_MS": "100"},
        )
        stable_sends = sends(outbound)
        assert len(stable_sends) == 1, stable_sends
        assert stable_sends[0]["clientmessageid"].isdigit() and len(stable_sends[0]["clientmessageid"]) == 19, stable_sends
        print("PASS retries deliver once under one stable client ID")

        outbound.unlink(missing_ok=True)
        lost_id = "8888888888888888888"
        acked = {
            "id": "m-acked",
            "chat_id": CHAT,
            "sender_name": "Synthetic User",
            "sender_id": "8:orgid:synthetic-account",
            "html": "<p>Already delivered once</p>",
            "arrival": "2026-12-13T09:30:00Z",
            "client_message_id": lost_id,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "compose_time": "2026-12-13T09:30:00Z",
            "properties": None,
        }
        syn_messages = json.loads((syn / "messages" / f"{CHAT}.json").read_text())
        syn_messages.append(acked)
        (syn / "messages" / f"{CHAT}.json").write_text(json.dumps(syn_messages))
        cache_name = f"chat-{hashlib.sha256(CHAT.encode()).hexdigest()}.json"
        cache_messages = json.loads((cache / cache_name).read_text())["payload"]
        cache_messages.append(acked)
        (cache / cache_name).write_text(json.dumps(envelope(cache_messages)))
        (cache / "outbox.json").write_text(json.dumps(envelope([{
            "id": "7777777777777777777",
            "chat_id": CHAT,
            "kind": "send",
            "message_id": "",
            "text": "Already delivered once",
            "arrival": "2026-12-13T09:30:00Z",
            "reply": None,
            "mentions": [],
            "state": "sending",
            "attempts": 1,
            "last_error": "recv failure",
            "created_at": 0,
            "client_id": lost_id,
        }])))
        reconciled = run_case(
            "09-lost-ack-reconciles",
            [{"t": 2.5, "type": "mark", "name": "reconciled"}],
            syn,
            cache,
            outbound,
        )
        assert sends(outbound) == [], f"Lost-ACK retry must not send a duplicate: {sends(outbound)}"
        assert outbox_records(cache) == [], f"Reconciled record must leave the outbox: {outbox_records(cache)}"
        print("PASS a lost ACK reconciles by client ID without a duplicate send")

        null_id = "9999999999999999999"
        acked_null = dict(acked, id="m-null-acked", client_message_id=null_id,
                          properties=json.dumps({"deletetime": None}))
        syn_messages = json.loads((syn / "messages" / f"{CHAT}.json").read_text())
        syn_messages.append(acked_null)
        (syn / "messages" / f"{CHAT}.json").write_text(json.dumps(syn_messages))
        cache_messages = json.loads((cache / cache_name).read_text())["payload"]
        cache_messages.append(acked_null)
        (cache / cache_name).write_text(json.dumps(envelope(cache_messages)))
        (cache / "outbox.json").write_text(json.dumps(envelope([{
            "id": "7777777777777777778",
            "chat_id": CHAT,
            "kind": "send",
            "message_id": "",
            "text": "Already delivered once",
            "arrival": "2026-12-13T09:30:00Z",
            "reply": None,
            "mentions": [],
            "state": "sending",
            "attempts": 1,
            "last_error": "recv failure",
            "created_at": 0,
            "client_id": null_id,
        }])))
        outbound_null = tmp / "outbound-null.jsonl"
        reconciled_null = run_case(
            "10-lost-ack-null-deletetime",
            [{"t": 2.5, "type": "mark", "name": "reconciled-null"}],
            syn,
            cache,
            outbound_null,
        )
        assert sends(outbound_null) == [], f"Null deletetime must not hide the ACKed message: {sends(outbound_null)}"
        assert outbox_records(cache) == [], f"Null-deletetime record must leave the outbox: {outbox_records(cache)}"
        print("PASS a lost ACK with null deletetime still reconciles without a duplicate send")

    print("ALL OUTBOX E2E CHECKS PASSED (10/10)")


if __name__ == "__main__":
    main()
