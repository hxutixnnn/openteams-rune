#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("DENSITY_PROOF_OUT", "target/density-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def seed(dir_path, cache_path):
    dir_path.mkdir(parents=True, exist_ok=True)
    (dir_path / "messages").mkdir(exist_ok=True)
    chats = [
        {
            "id": "chat-density-1",
            "title": "Density Test",
            "preview": "Checking compact layout",
            "unread": False,
            "unread_count": 0,
            "ts": "2026-12-13T12:01:00Z",
            "folder_id": None,
            "members": [
                {"id": ACCOUNT, "name": "Synthetic User"},
                {"id": "8:orgid:sam-1", "name": "Sam Sample"},
            ],
            "muted": False,
            "pinned": False,
            "thread_type": "chat",
            "team_name": "",
            "last_id": "m2",
            "last_sender": "Synthetic User",
        },
    ]
    msgs = [
        {
            "id": "m1",
            "chat_id": "chat-density-1",
            "sender_name": "Sam Sample",
            "sender_id": "8:orgid:sam-1",
            "html": "<p>Incoming message for density check</p>",
            "arrival": "2026-12-13T12:00:00Z",
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "delivery": "",
            "compose_time": "2026-12-13T12:00:00Z",
            "properties": None,
        },
        {
            "id": "m2",
            "chat_id": "chat-density-1",
            "sender_name": "Synthetic User",
            "sender_id": ACCOUNT,
            "html": "<p>Outgoing message for density check</p>",
            "arrival": "2026-12-13T12:01:00Z",
            "client_message_id": None,
            "reactions": [],
            "links": [],
            "mentions_me": False,
            "mentions": [],
            "reply_to": None,
            "attachments": [],
            "pinned": False,
            "delivery": "",
            "compose_time": "2026-12-13T12:01:00Z",
            "properties": None,
        },
    ]
    (dir_path / "chats.json").write_text(json.dumps(chats))
    (dir_path / "folders.json").write_text(json.dumps([]))
    (dir_path / "messages" / "chat-density-1.json").write_text(json.dumps(msgs))

    envelope = lambda payload: {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}
    name = "chat-" + hashlib.sha256(b"chat-density-1").hexdigest() + ".json"
    (cache_path / name).write_text(json.dumps(envelope(msgs)))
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


def find_el(tree, key):
    for e in tree.get("elements", []):
        if e.get("key") == key:
            return e
    return None


def rect_h(el):
    r = el.get("rect") or el.get("bounds") or {}
    if isinstance(r, list) and len(r) == 4:
        return float(r[3])
    return float(r.get("h", r.get("height", 0)))


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)
        syn = tmp / "syn"
        cache = tmp / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        outbound = tmp / "outbound.jsonl"
        seed(syn, cache)

        t_comf = run_case("01-comfortable-default", [{"t": 0.6, "type": "mark", "name": "init"}], syn, cache, outbound)
        btn_comf = find_el(t_comf, "teams-toggle-density")
        assert btn_comf is not None, "Missing teams-toggle-density button in header"
        assert btn_comf.get("label") == "Comfortable", f"Expected Comfortable default, got {btn_comf}"
        av_comf = find_el(t_comf, "teams-avatar")
        inc_comf = find_el(t_comf, "teams-incoming")
        assert av_comf is not None and inc_comf is not None, "Missing incoming avatar or bubble"
        av_comf_h = rect_h(av_comf)
        inc_comf_h = rect_h(inc_comf)
        assert abs(av_comf_h - 30.0) <= 1.0, f"Expected 30px avatar in Comfortable mode, got {av_comf_h}"
        print(f"PASS default Comfortable mode renders (avatar_h={av_comf_h}, bubble_h={inc_comf_h})")

        t_comp = run_case(
            "02-compact-toggled",
            [
                {"t": 0.6, "type": "tap", "key": "teams-toggle-density", "wait_s": 10},
                {"t": 1.2, "type": "mark", "name": "compact"},
            ],
            syn,
            cache,
            outbound,
        )
        btn_comp = find_el(t_comp, "teams-toggle-density")
        assert btn_comp is not None and btn_comp.get("label") == "Compact", f"Expected Compact after toggle, got {btn_comp}"
        av_comp = find_el(t_comp, "teams-avatar")
        inc_comp = find_el(t_comp, "teams-incoming")
        av_comp_h = rect_h(av_comp)
        inc_comp_h = rect_h(inc_comp)
        assert abs(av_comp_h - 22.0) <= 1.0, f"Expected 22px avatar in Compact mode, got {av_comp_h}"
        assert inc_comp_h < inc_comf_h, f"Expected Compact bubble height ({inc_comp_h}) < Comfortable ({inc_comf_h})"
        print(f"PASS Compact mode shrinks avatar and bubble spacing (avatar_h={av_comp_h}, bubble_h={inc_comp_h})")

        t_restored = run_case(
            "03-comfortable-restored",
            [
                {"t": 0.6, "type": "tap", "key": "teams-toggle-density", "wait_s": 10},
                {"t": 1.1, "type": "tap", "key": "teams-toggle-density", "wait_s": 10},
                {"t": 1.6, "type": "mark", "name": "restored"},
            ],
            syn,
            cache,
            outbound,
        )
        btn_rest = find_el(t_restored, "teams-toggle-density")
        assert btn_rest is not None and btn_rest.get("label") == "Comfortable", f"Expected Comfortable restored, got {btn_rest}"
        av_rest_h = rect_h(find_el(t_restored, "teams-avatar"))
        inc_rest_h = rect_h(find_el(t_restored, "teams-incoming"))
        assert abs(av_rest_h - 30.0) <= 1.0 and abs(inc_rest_h - inc_comf_h) <= 1.0, (
            f"Expected restored Comfortable metrics, got avatar_h={av_rest_h}, bubble_h={inc_rest_h}"
        )
        print(f"PASS toggling again restores Comfortable mode cleanly (avatar_h={av_rest_h}, bubble_h={inc_rest_h})")

    print("ALL DENSITY E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
