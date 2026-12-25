#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import subprocess
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("POPOUT_CHAT_PROOF_OUT", "target/popout-chat-proof"))
MAIN_CHAT = "chat-popout-main"
POPOUT_CHAT = "chat-popout-window"


def popout_key(chat_id):
    sid = fx.sid(chat_id)
    return "window-" + hashlib.sha256(sid.encode()).hexdigest()[:26]


def fixture(root):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [
        fx.chat(MAIN_CHAT, "Main Chat", ts="2026-12-13T09:10:00Z", last="main-1"),
        fx.chat(POPOUT_CHAT, "Popout Chat", ts="2026-12-13T09:05:00Z", last="popout-1"),
    ]
    messages = {
        MAIN_CHAT: [fx.message(MAIN_CHAT, "main-1", fx.SAM, "Sam Sample", "<p>Main message</p>")],
        POPOUT_CHAT: [fx.message(POPOUT_CHAT, "popout-1", fx.SAM, "Sam Sample", "<p>Popout only message</p>")],
    }
    fx.seed(syn, cache, chats, messages)
    outbound.write_text("")
    return syn, cache, outbound


def open_popout_menu(chat_id, lead=0.0):
    return [
        {"t": 1.0 + lead, "type": "click", "key": "ib-" + fx.sid(chat_id), "button": "secondary", "wait_s": 10},
        {"t": 1.6 + lead, "type": "mark", "name": "menu"},
        {"t": 1.85 + lead, "type": "click", "key": "popup-item-popout-chat", "wait_s": 10},
    ]


def run_case(name, actions, syn, cache, outbound, window=None):
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        home, dirs = root / "home", root / "dirs"
        home.mkdir()
        dirs.mkdir()
        script = root / f"{name}.json"
        script.write_text(json.dumps(actions))
        env = os.environ.copy()
        env.update({
            "HOME": str(home),
            "RUNE_DIRS_ROOT": str(dirs),
            "OPENTEAMS_RUNE_CACHE_DIR": str(cache),
            "OPENTEAMS_RUNE_SYNTHETIC_TEAMS": str(syn),
            "OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND": str(outbound),
            "OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS": "50",
            "TZ": "UTC",
        })
        tree_path = OUT / f"{name}.tree.json"
        snap = OUT / f"{name}.png"
        args = [
            fx.BIN, "--teams", "--harness-writes", "--teams-marks", "--no-local-server", "--scene", "session",
            "--settle", "--realtime", "--size", "1440x900", "--scale", "1", "--script", str(script),
            "--snap", str(snap), "--tree", str(tree_path),
        ]
        if window:
            args += ["--window", window]
        result = subprocess.run(args, env=env, text=True, capture_output=True, timeout=120)
        (OUT / f"{name}.log").write_text(result.stdout + "\n" + result.stderr)
        assert result.returncode == 0, (name, result.returncode, result.stderr[-1200:])
        return json.loads(tree_path.read_text()), result.stdout


def initializations(output):
    return sum(line.startswith("teams-fixture\t") for line in output.splitlines())


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        actions = open_popout_menu(POPOUT_CHAT) + [{"t": 4.0, "type": "mark", "name": "opened"}]
        popout, output = run_case("01-popout-window", actions, syn, cache, outbound, popout_key(POPOUT_CHAT))
        text = fx.all_text(popout)
        keys = fx.keys_of(popout)
        assert initializations(output) == 2, output[-800:]
        assert popout["title"] == "Popout Chat", popout["title"]
        assert "Popout only message" in text and "Main message" not in text, text
        assert "composer" in keys and "ib-" + fx.sid(POPOUT_CHAT) in keys, sorted(keys)[:40]
        print("PASS pop out chat opens a second window on that chat with its own title and messages")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        menu_tree, _ = run_case(
            "02-menu-item",
            [
                {"t": 1.0, "type": "click", "key": "ib-" + fx.sid(POPOUT_CHAT), "button": "secondary", "wait_s": 10},
                {"t": 1.8, "type": "mark", "name": "menu"},
            ],
            syn, cache, outbound,
        )
        assert "popup-item-popout-chat" in fx.keys_of(menu_tree), sorted(fx.keys_of(menu_tree))[:50]
        assert "Pop out chat" in fx.all_text(menu_tree), fx.all_text(menu_tree)
        print("PASS the Teams chat menu offers Pop out chat")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        main_tree, output = run_case(
            "03-main-window-stays",
            open_popout_menu(POPOUT_CHAT) + [{"t": 3.5, "type": "mark", "name": "opened"}],
            syn, cache, outbound,
        )
        text = fx.all_text(main_tree)
        assert initializations(output) == 2, output[-800:]
        assert main_tree["title"] == "OpenTeams Rune", main_tree["title"]
        assert "Main message" in text and "Popout only message" not in text, text
        assert "ib-" + fx.sid(POPOUT_CHAT) in fx.keys_of(main_tree), sorted(fx.keys_of(main_tree))[:50]
        print("PASS the original window keeps its own chat while the pop-out opens")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        actions = open_popout_menu(POPOUT_CHAT) + [
            {"t": 2.9, "type": "mark", "name": "popout"},
            {"t": 3.4, "type": "click", "key": "ib-" + fx.sid(POPOUT_CHAT), "button": "secondary", "wait_s": 10},
            {"t": 4.0, "type": "mark", "name": "menu"},
            {"t": 4.25, "type": "click", "key": "popup-item-popout-chat", "wait_s": 10},
            {"t": 5.0, "type": "mark", "name": "again"},
        ]
        popout, output = run_case("04-duplicate-focus", actions, syn, cache, outbound, popout_key(POPOUT_CHAT))
        assert initializations(output) == 2, output[-800:]
        assert popout["title"] == "Popout Chat" and "Popout only message" in fx.all_text(popout), popout["title"]
        print("PASS popping out an already-open chat focuses its existing window")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        actions = open_popout_menu(POPOUT_CHAT) + [
            {"t": 2.9, "type": "mark", "name": "popout"},
            {"t": 3.4, "type": "click", "key": "ib-" + fx.sid(MAIN_CHAT), "button": "secondary", "wait_s": 10},
            {"t": 4.0, "type": "mark", "name": "menu"},
            {"t": 4.25, "type": "click", "key": "popup-item-popout-chat", "wait_s": 10},
            {"t": 5.2, "type": "mark", "name": "second"},
        ]
        second, output = run_case("05-second-chat", actions, syn, cache, outbound, popout_key(MAIN_CHAT))
        assert initializations(output) == 3, output[-800:]
        assert second["title"] == "Main Chat" and "Main message" in fx.all_text(second), second["title"]
        print("PASS popping out another chat opens a separate window for it")

    print("ALL POP OUT CHAT E2E CHECKS PASSED (5/5)")


if __name__ == "__main__":
    main()
