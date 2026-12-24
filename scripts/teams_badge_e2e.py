#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("BADGE_PROOF_OUT", "target/badge-proof"))
ALPHA = "chat-badge-1"
BETA = "chat-badge-2"
GAMMA = "chat-badge-3"
DELTA = "chat-badge-4"


def fixture(root):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [
        fx.chat(ALPHA, "Alpha", unread=3, last="m1"),
        fx.chat(BETA, "Beta", unread=2, last="m2"),
        fx.chat(GAMMA, "Gamma", unread=4, muted=True, last="m3"),
        fx.chat(DELTA, "Delta", unread=1, last="m4"),
    ]
    messages = {
        ALPHA: [fx.message(ALPHA, "m1", fx.SAM, "Sam Sample", "<p>Alpha</p>")],
        BETA: [fx.message(BETA, "m2", fx.SAM, "Sam Sample", "<p>Beta</p>")],
        GAMMA: [fx.message(GAMMA, "m3", fx.SAM, "Sam Sample", "<p>Gamma</p>")],
        DELTA: [fx.message(DELTA, "m4", fx.SAM, "Sam Sample", "<p>Delta</p>")],
    }
    fx.seed(syn, cache, chats, messages)
    (syn / "mute_chat.json").write_text(json.dumps({"status": 200, "body": {}}))
    return syn, cache, outbound


def click(t, key, secondary=False):
    action = {"t": t, "type": "click", "key": key, "wait_s": 10}
    if secondary:
        action["button"] = "secondary"
    return action


def badges(outbound):
    return [row["count"] for row in fx.records(outbound) if row.get("type") == "dock_badge"]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        tree = fx.run_case(
            "01-badge-counts",
            [
                {"t": 0.9, "type": "mark", "name": "initial"},
                {"t": 1.4, "type": "tap", "key": f"ib-{fx.sid(ALPHA)}", "wait_s": 10},
                click(2.2, f"ib-{fx.sid(DELTA)}", secondary=True),
                click(2.7, "popup-item-hide-chat"),
                {"t": 3.4, "type": "mark", "name": "hidden"},
                click(4.0, f"ib-{fx.sid(BETA)}", secondary=True),
                click(4.5, "popup-item-mute-chat"),
                {"t": 5.4, "type": "mark", "name": "muted"},
                {"t": 5.9, "type": "tap", "key": f"teams-unhide-{fx.sid(DELTA)}", "wait_s": 10},
                {"t": 6.8, "type": "mark", "name": "shown"},
            ],
            syn, cache, outbound, OUT,
            extra_env={"OPENTEAMS_RUNE_SYNTHETIC_DOCK_BADGE": "1"},
        )
        counts = badges(outbound)
        assert counts == [6, 3, 2, 0, 1], counts
        keys = fx.keys_of(tree)
        assert f"ib-{fx.sid(DELTA)}" in keys, keys
        assert f"teams-muted-badge-{fx.sid(BETA)}" in keys, keys
        assert "teams-hidden-section" not in keys, keys
        print("PASS dock badge counts total unread and clears after read, hide and mute changes")

    print("ALL BADGE E2E CHECKS PASSED (1/1)")


if __name__ == "__main__":
    main()
