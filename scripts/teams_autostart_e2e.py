#!/usr/bin/env python3
import json
import os
import pathlib
import subprocess
import sys
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("AUTOSTART_PROOF_OUT", "target/autostart-proof"))
CHAT = "chat-autostart-1"
LABEL = "io.github.hxutixnnn.openteams-rune"


def run_app(name, actions, syn, cache, outbound, home, dirs):
    script = home.parent / f"{name}.json"
    script.write_text(json.dumps(actions))
    env = os.environ.copy()
    env.update({
        "HOME": str(home),
        "RUNE_DIRS_ROOT": str(dirs),
        "OPENTEAMS_RUNE_CACHE_DIR": str(cache),
        "OPENTEAMS_RUNE_SYNTHETIC_TEAMS": str(syn),
        "OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND": str(outbound),
        "OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS": "50",
    })
    tree = OUT / f"{name}.tree.json"
    result = subprocess.run(
        [fx.BIN, "--teams", "--no-local-server", "--scene", "session", "--settle", "--realtime",
         "--harness-writes", "--size", "1440x900", "--scale", "1", "--script", str(script),
         "--tree", str(tree)],
        env=env, text=True, capture_output=True, timeout=120,
    )
    (OUT / f"{name}.log").write_text(result.stdout + "\n" + result.stderr)
    assert result.returncode == 0, (name, result.returncode, result.stderr[-1200:])
    return json.loads(tree.read_text())


def settings_actions(toggle):
    actions = [
        {"t": 0.6, "type": "click", "key": "composer", "wait_s": 10},
        {"t": 1.0, "type": "type", "text": "/settings"},
        {"t": 1.6, "type": "key", "name": "Enter"},
        {"t": 2.1, "type": "wheel", "x": 900, "y": 600, "dy": -560},
    ]
    if toggle:
        actions.append({"t": 2.6, "type": "tap", "key": "teams-auto-start-switch", "wait_s": 10})
        actions.append({"t": 3.2, "type": "tap", "key": "settings-back", "wait_s": 10})
    actions.append({"t": 4.4, "type": "mark", "name": "done"})
    return actions


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
        home, dirs = root / "home", root / "dirs"
        home.mkdir()
        dirs.mkdir()
        outbound.write_text("")
        chats = [fx.chat(CHAT, "Auto-start Proof")]
        messages = {CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Hello</p>")]}
        fx.seed(syn, cache, chats, messages)
        plist = home / "Library/LaunchAgents" / f"{LABEL}.plist"

        if sys.platform != "darwin":
            tree = run_app("01-platform-hidden", settings_actions(False), syn, cache, outbound, home, dirs)
            keys = fx.keys_of(tree)
            assert "teams-auto-start-switch" not in keys, sorted(k for k in keys if "auto-start" in k)
            assert not plist.exists(), plist
            print("PASS auto-start is hidden on this platform and writes no LaunchAgent")
            print("ALL AUTOSTART E2E CHECKS PASSED (1/1)")
            return

        tree = run_app("01-enable", settings_actions(True), syn, cache, outbound, home, dirs)
        assert plist.is_file(), plist
        body = plist.read_text()
        assert f"<string>{LABEL}</string>" in body and "<key>RunAtLoad</key>" in body and "<true/>" in body, body
        assert "opencode-desktop" in body, body
        print("PASS enabling the switch writes the LaunchAgent plist with RunAtLoad")

        plist.unlink()
        tree = run_app("02-apply-at-launch", [{"t": 1.4, "type": "mark", "name": "launch"}], syn, cache, outbound, home, dirs)
        assert plist.is_file(), plist
        print("PASS a saved auto-start setting recreates the LaunchAgent at launch")

        tree = run_app("03-disable", settings_actions(True), syn, cache, outbound, home, dirs)
        assert not plist.exists(), plist
        print("PASS disabling the switch removes the LaunchAgent plist")

    print("ALL AUTOSTART E2E CHECKS PASSED (4/4)")


if __name__ == "__main__":
    main()
