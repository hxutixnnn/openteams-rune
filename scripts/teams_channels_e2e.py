#!/usr/bin/env python3
import base64
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("CHANNELS_PROOF_OUT", "target/channels-proof"))
CHAT = "chat-channels-1"
TEAM = "00000000-0000-0000-0000-0000000000d1"
CHANNEL = "general-channel"
TXT_URL = "https://example.sharepoint.com/sites/eng/Shared%20Documents/notes.txt"
ZIP_URL = "https://example.sharepoint.com/sites/eng/Shared%20Documents/archive.zip"
BASE = "https://graph.microsoft.com/beta"
POSTS_URL = f"{BASE}/teams/{TEAM}/channels/{CHANNEL}/messages?$expand=replies"


def fixture(root, teams_status=200, teams_value=None, with_files=False):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(CHAT, "Channel Proof")]
    messages = {CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Hello</p>")]}
    fx.seed(syn, cache, chats, messages)
    teams_value = [] if teams_value is None else teams_value
    fx.graph_fixture(syn, "teams", {"value": teams_value}, teams_status)
    if teams_status == 200 and teams_value:
        fx.graph_fixture(syn, f"channels-{TEAM}", {"value": [
            {"id": CHANNEL, "displayName": "General"},
            {"id": "random-channel", "displayName": "Random"},
        ]})
        fx.graph_fixture(syn, f"posts-{CHANNEL}", {"value": [{
            "id": "post-1",
            "from": {"user": {"displayName": "Sam Sample"}},
            "body": {"contentType": "html", "content": "<p>Launch plan</p>"},
            "createdDateTime": "2026-12-13T09:00:00Z",
            "replies": [{
                "id": "reply-1",
                "from": {"user": {"displayName": "Ada Example"}},
                "body": {"contentType": "html", "content": "<p>Looks good</p>"},
                "createdDateTime": "2026-12-13T09:05:00Z",
            }],
        }]})
    if with_files:
        fx.graph_fixture(syn, "files-folder", {"id": "folder-1", "parentReference": {"driveId": "drive-1"}})
        fx.graph_fixture(syn, "file-children", {"value": [
            {"id": "file-txt", "name": "notes.txt", "size": 13, "webUrl": TXT_URL},
            {"id": "file-zip", "name": "archive.zip", "size": 30, "webUrl": ZIP_URL},
        ]})
        (syn / "preview.json").write_text(json.dumps({"files": {
            TXT_URL: {"status": 200, "base64": base64.b64encode(b"Channel notes\n").decode()},
        }}))
    return syn, cache, outbound


def team():
    return {"id": TEAM, "displayName": "Engineering"}


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root, teams_value=[team()])
        fx.run_case(
            "01-loading",
            [
                {"t": 0.5, "type": "tap", "key": "teams-channels-toggle", "wait_s": 10},
                {"t": 0.8, "type": "mark", "name": "loading"},
            ],
            syn, cache, outbound, OUT,
            extra_env={"OPENTEAMS_RUNE_SYNTHETIC_GRAPH_DELAY_MS": "2000"},
        )
        tree = json.loads((OUT / "01-loading.tree.json").read_text())
        assert "teams-channels-loading" in fx.keys_of(tree), fx.keys_of(tree)
        print("PASS channels section shows its loading state")

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root, teams_value=[team()])
        outbound.write_text("")
        tree = fx.run_case(
            "02-list-and-cache",
            [
                {"t": 0.5, "type": "tap", "key": "teams-channels-toggle", "wait_s": 10},
                {"t": 1.6, "type": "mark", "name": "listed"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert f"teams-team-{TEAM}" in keys and f"teams-channel-{CHANNEL}" in keys, keys
        assert "Engineering" in text and "General" in text and "Random" in text, text
        calls = fx.graph_calls(outbound)
        assert [call["method"] + " " + call["url"] for call in calls] == [
            f"GET {BASE}/me/joinedTeams",
            f"GET {BASE}/teams/{TEAM}/channels",
        ], calls
        assert all(call["authorization"] == "Bearer synthetic-graph" for call in calls), calls
        cached = json.loads((cache / "teams_channels.json").read_text())["payload"]
        assert cached[0]["id"] == TEAM and [c["id"] for c in cached[0]["channels"]] == [CHANNEL, "random-channel"], cached
        print("PASS Teams and channels load with exact Graph requests and are cached")

        outbound.write_text("")
        (syn / "graph-teams.json").unlink()
        tree = fx.run_case(
            "03-cached",
            [
                {"t": 0.5, "type": "tap", "key": "teams-channels-toggle", "wait_s": 10},
                {"t": 1.2, "type": "mark", "name": "cached"},
            ],
            syn, cache, outbound, OUT,
        )
        keys = fx.keys_of(tree)
        assert f"teams-channel-{CHANNEL}" in keys, keys
        assert fx.graph_calls(outbound) == [], fx.graph_calls(outbound)
        print("PASS the cached Teams and channels stay visible without a request")

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root, teams_value=[])
        tree = fx.run_case(
            "04-empty",
            [
                {"t": 0.5, "type": "tap", "key": "teams-channels-toggle", "wait_s": 10},
                {"t": 1.4, "type": "mark", "name": "empty"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-channels-empty" in keys and "No teams or channels" in text, text
        print("PASS channels section shows its empty state")

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root, teams_status=500)
        tree = fx.run_case(
            "05-error",
            [
                {"t": 0.5, "type": "tap", "key": "teams-channels-toggle", "wait_s": 10},
                {"t": 1.4, "type": "mark", "name": "error"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-channels-error" in keys and "Teams HTTP 500" in text, text
        print("PASS channels section shows its error state")

    with tempfile.TemporaryDirectory() as td:
        outer = pathlib.Path(td)
        syn, cache, outbound = fixture(outer / "case", teams_value=[team()], with_files=True)
        outbound.write_text("")
        tree = fx.run_case(
            "06-files-preview",
            [
                {"t": 0.5, "type": "tap", "key": "teams-channels-toggle", "wait_s": 10},
                {"t": 0.9, "type": "tap", "key": f"teams-channel-{CHANNEL}", "wait_s": 10},
                {"t": 2.0, "type": "tap", "key": "teams-channel-tab-files", "wait_s": 10},
                {"t": 2.9, "type": "tap", "key": "teams-channel-file-file-txt", "wait_s": 10},
                {"t": 4.0, "type": "mark", "name": "preview"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-channel-dialog" in keys, keys
        assert "teams-channel-file-file-txt" in keys and "notes.txt" in text, text
        assert "teams-file-preview" in keys and "teams-file-preview-text" in keys, keys
        assert "Channel notes" in text, text
        calls = fx.graph_calls(outbound)
        assert [call["url"] for call in calls] == [
            f"{BASE}/me/joinedTeams",
            f"{BASE}/teams/{TEAM}/channels",
            POSTS_URL,
            f"{BASE}/teams/{TEAM}/channels/{CHANNEL}/filesFolder",
            f"{BASE}/drives/drive-1/items/folder-1/children",
        ], calls
        previews = [row for row in fx.records(outbound) if row.get("type") == "file_preview"]
        assert previews == [{"type": "file_preview", "method": "GET", "url": TXT_URL, "authorization": "Bearer synthetic-graph"}], previews
        print("PASS the channel Files tab reads filesFolder and drive children, then previews a safe file")

    with tempfile.TemporaryDirectory() as td:
        outer = pathlib.Path(td)
        syn, cache, outbound = fixture(outer / "case", teams_value=[team()], with_files=True)
        external = outer / "opened.jsonl"
        tree = fx.run_case(
            "07-files-external",
            [
                {"t": 0.5, "type": "tap", "key": "teams-channels-toggle", "wait_s": 10},
                {"t": 0.9, "type": "tap", "key": f"teams-channel-{CHANNEL}", "wait_s": 10},
                {"t": 2.0, "type": "tap", "key": "teams-channel-tab-files", "wait_s": 10},
                {"t": 2.9, "type": "tap", "key": "teams-channel-file-file-zip", "wait_s": 10},
                {"t": 3.8, "type": "mark", "name": "external"},
            ],
            syn, cache, outbound, OUT,
            extra_env={"HARNESS_OPEN_EXTERNAL_LOG": str(external)},
        )
        opens = [json.loads(line) for line in external.read_text().splitlines() if line.strip()]
        assert [(row["kind"], row["url"]) for row in opens] == [("openExternal", ZIP_URL)], opens
        assert "teams-file-preview" not in fx.keys_of(tree), fx.keys_of(tree)
        print("PASS a non-previewable channel file keeps the external Open action")

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root, teams_value=[team()])
        url = f"https://teams.microsoft.com/l/channel/{CHANNEL}/General?groupId={TEAM}"
        tree = fx.run_case(
            "08-channel-link",
            [
                {"t": 0.3, "open_url": url},
                {"t": 2.2, "type": "mark", "name": "linked"},
            ],
            syn, cache, outbound, OUT,
        )
        keys = fx.keys_of(tree)
        assert "teams-channel-dialog" in keys, keys
        assert any(e.get("key") == "teams-channel-title" and e.get("text") == "General" for e in tree["elements"]), tree["elements"]
        print("PASS an msteams channel link opens the channel view")

    print("ALL CHANNELS E2E CHECKS PASSED (8/8)")


if __name__ == "__main__":
    main()
