#!/usr/bin/env python3
import copy
import hashlib
import json
import os
import pathlib
import tempfile
import threading
import time

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("CHANNEL_POSTS_PROOF_OUT", "target/channel-posts-proof"))
CHAT = "chat-channel-posts-1"
TEAM = "00000000-0000-0000-0000-0000000000d2"
CHANNEL = "general-channel"
BASE = "https://graph.microsoft.com/beta"
POSTS_URL = f"{BASE}/teams/{TEAM}/channels/{CHANNEL}/messages?$expand=replies"
POST_URL = f"{BASE}/teams/{TEAM}/channels/{CHANNEL}/messages"
REPLY_URL = f"{BASE}/teams/{TEAM}/channels/{CHANNEL}/messages/post-1/replies"


def post(post_id, sender, content, replies=None, subject=None, announcement=False):
    item = {
        "id": post_id,
        "from": {"user": {"displayName": sender}},
        "body": {"contentType": "html", "content": content},
        "createdDateTime": "2026-12-13T09:00:00Z",
        "replies": replies or [],
    }
    if subject is not None:
        item["subject"] = subject
    if announcement:
        item["attachments"] = [{"id": "banner", "contentType": "application/vnd.microsoft.teams.messaging-announcementBanner"}]
    return item


def reply(reply_id, sender, content):
    return {
        "id": reply_id,
        "from": {"user": {"displayName": sender}},
        "body": {"contentType": "html", "content": content},
        "createdDateTime": "2026-12-13T09:05:00Z",
    }


def fixture(root, posts=None, create_status=201):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(CHAT, "Channel Posts Proof")]
    messages = {CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Hello</p>")]}
    fx.seed(syn, cache, chats, messages)
    fx.graph_fixture(syn, "teams", {"value": [{"id": TEAM, "displayName": "Engineering"}]})
    fx.graph_fixture(syn, f"channels-{TEAM}", {"value": [{"id": CHANNEL, "displayName": "General"}]})
    posts = posts if posts is not None else [
        post("post-1", "Sam Sample", "<p>Launch plan</p>", [reply("reply-1", "Ada Example", "<p>Looks good</p>")]),
    ]
    fx.graph_fixture(syn, f"posts-{CHANNEL}", {"value": posts})
    fx.graph_fixture(syn, "create-post", post("post-new", "Synthetic User", "<p>Hello channel</p>"), create_status)
    fx.graph_fixture(syn, "create-reply", reply("reply-new", "Synthetic User", "<p>Reply text</p>"))
    return syn, cache, outbound


def open_channel(t=0.9):
    return [
        {"t": 0.5, "type": "tap", "key": "teams-channels-toggle", "wait_s": 10},
        {"t": t, "type": "tap", "key": f"teams-channel-{CHANNEL}", "wait_s": 10},
    ]


def read_follows(cache):
    path = cache / "teams_channel_follows.json"
    if not path.exists():
        return None
    try:
        return json.loads(path.read_text())["payload"]
    except (ValueError, KeyError):
        return None


def update_posts(syn, cache, posts, thread=None, muted=False, timeout=15.0):
    def ready():
        state = read_follows(cache)
        if not state:
            return False
        if thread:
            return thread in state.get("threads", {})
        if not state.get("channels", {}).get(CHANNEL):
            return False
        return not muted or CHANNEL in state.get("muted", [])

    def run():
        start = time.monotonic()
        while time.monotonic() - start < timeout:
            if ready():
                break
            time.sleep(0.05)
        fx.graph_fixture(syn, f"posts-{CHANNEL}", {"value": posts})
    worker = threading.Thread(target=run, daemon=True)
    worker.start()
    return worker


def graph_requests(outbound):
    return [(row["method"], row["url"], row.get("body")) for row in fx.graph_calls(outbound)]


def notifications(outbound):
    return [row for row in fx.records(outbound) if row.get("type") == "notification"]


def follow_state(cache):
    return json.loads((cache / "teams_channel_follows.json").read_text())["payload"]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        tree = fx.run_case(
            "01-read-posts",
            open_channel() + [{"t": 2.3, "type": "mark", "name": "read"}],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-channel-dialog" in keys, keys
        assert "teams-channel-post-post-1" in keys and "teams-channel-reply-reply-1" in keys, keys
        assert "Sam Sample: Launch plan" in text and "Ada Example: Looks good" in text, text
        assert graph_requests(outbound) == [
            ("GET", f"{BASE}/me/joinedTeams", None),
            ("GET", f"{BASE}/teams/{TEAM}/channels", None),
            ("GET", POSTS_URL, None),
        ], graph_requests(outbound)
        print("PASS a channel opens with its posts, replies and exact Graph reads")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        tree = fx.run_case(
            "02-post",
            open_channel() + [
                {"t": 1.9, "type": "click", "key": "teams-channel-composer", "wait_s": 10},
                {"t": 2.2, "type": "type", "text": "Hello channel"},
                {"t": 3.0, "type": "tap", "key": "teams-channel-send", "wait_s": 10},
                {"t": 4.1, "type": "mark", "name": "posted"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-channel-post-post-new" in keys and "Hello channel" in text, text
        post_call = [row for row in fx.graph_calls(outbound) if row["method"] == "POST"]
        assert post_call == [{
            "type": "graph",
            "method": "POST",
            "url": POST_URL,
            "authorization": "Bearer synthetic-graph",
            "body": {"body": {"contentType": "html", "content": "<p>Hello channel</p>"}},
        }], post_call
        print("PASS the channel composer posts the exact Graph HTML body and shows the new post")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        tree = fx.run_case(
            "03-reply",
            open_channel() + [
                {"t": 1.9, "type": "tap", "key": "teams-channel-reply-post-1", "wait_s": 10},
                {"t": 2.2, "type": "click", "key": "teams-channel-composer", "wait_s": 10},
                {"t": 2.5, "type": "type", "text": "Reply text"},
                {"t": 3.3, "type": "tap", "key": "teams-channel-send", "wait_s": 10},
                {"t": 4.4, "type": "mark", "name": "replied"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-channel-reply-reply-new" in keys and "Reply text" in text, text
        post_call = [row for row in fx.graph_calls(outbound) if row["method"] == "POST"]
        assert post_call == [{
            "type": "graph",
            "method": "POST",
            "url": REPLY_URL,
            "authorization": "Bearer synthetic-graph",
            "body": {"body": {"contentType": "html", "content": "<p>Reply text</p>"}},
        }], post_call
        print("PASS replying in a thread posts to the Graph replies endpoint")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td), create_status=403)
        outbound.write_text("")
        tree = fx.run_case(
            "04-post-failure",
            open_channel() + [
                {"t": 1.9, "type": "click", "key": "teams-channel-composer", "wait_s": 10},
                {"t": 2.2, "type": "type", "text": "Hello channel"},
                {"t": 3.0, "type": "tap", "key": "teams-channel-send", "wait_s": 10},
                {"t": 4.0, "type": "mark", "name": "failed"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-channel-post-post-new" not in keys, keys
        assert "Could not update the channel" in text and "Teams HTTP 403" in text, text
        print("PASS a rejected channel post raises the failure toast")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        updated = [post("post-1", "Sam Sample", "<p>Launch plan</p>"), post("post-2", "Sam Sample", "<p>New post</p>")]
        worker = update_posts(syn, cache, updated)
        tree = fx.run_case(
            "05-follow-channel",
            open_channel() + [
                {"t": 2.2, "type": "tap", "key": "teams-channel-follow", "wait_s": 10},
                {"t": 12.0, "type": "mark", "name": "notified"},
            ],
            syn, cache, outbound, OUT,
            extra_env={"OPENTEAMS_RUNE_SYNTHETIC_CHANNEL_POLL_MS": "150"},
        )
        worker.join(timeout=2)
        notes = notifications(outbound)
        assert len(notes) == 1, notes
        assert notes[0]["chat"] == CHANNEL and notes[0]["messageId"] == "post-2", notes[0]
        assert notes[0]["title"] == "Teams · General" and notes[0]["body"] == "Sam Sample: New post", notes[0]
        state = follow_state(cache)
        assert state["channels"][CHANNEL] == ["post-1", "post-2"], state
        print("PASS following a channel notifies once for a new post and persists seen posts")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        updated = [post("post-1", "Sam Sample", "<p>Launch plan</p>"), post("post-2", "Sam Sample", "<p>New post</p>")]
        worker = update_posts(syn, cache, updated, muted=True)
        tree = fx.run_case(
            "06-muted-channel",
            open_channel() + [
                {"t": 2.2, "type": "tap", "key": "teams-channel-follow", "wait_s": 10},
                {"t": 2.8, "type": "tap", "key": "teams-channel-mute", "wait_s": 10},
                {"t": 12.0, "type": "mark", "name": "muted"},
            ],
            syn, cache, outbound, OUT,
            extra_env={"OPENTEAMS_RUNE_SYNTHETIC_CHANNEL_POLL_MS": "150"},
        )
        worker.join(timeout=2)
        assert notifications(outbound) == [], notifications(outbound)
        state = follow_state(cache)
        assert state["channels"][CHANNEL] == ["post-1", "post-2"] and CHANNEL in state["muted"], state
        print("PASS a muted channel suppresses notifications while recording seen posts")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        updated = [post("post-1", "Sam Sample", "<p>Launch plan</p>", [
            reply("reply-1", "Ada Example", "<p>Looks good</p>"),
            reply("reply-new", "Ada Example", "<p>New reply</p>"),
        ])]
        worker = update_posts(syn, cache, updated, thread=f"{CHANNEL}::post-1")
        fx.run_case(
            "07-follow-thread",
            open_channel() + [
                {"t": 2.1, "type": "tap", "key": "teams-channel-follow-thread-post-1", "wait_s": 10},
                {"t": 12.0, "type": "mark", "name": "thread"},
            ],
            syn, cache, outbound, OUT,
            extra_env={"OPENTEAMS_RUNE_SYNTHETIC_CHANNEL_POLL_MS": "150"},
        )
        worker.join(timeout=2)
        notes = notifications(outbound)
        assert len(notes) == 1, notes
        assert notes[0]["chat"] == CHANNEL and notes[0]["messageId"] == "reply-new", notes[0]
        assert notes[0]["body"] == "Ada Example: New reply", notes[0]
        state = follow_state(cache)
        assert state["threads"][f"{CHANNEL}::post-1"] == ["reply-1", "reply-new"], state
        print("PASS following a thread notifies once for its new reply")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        outbound.write_text("")
        updated = [post("post-1", "Sam Sample", "<p>Launch plan</p>"), post("post-2", "Sam Sample", "<p>New post</p>")]
        worker = update_posts(syn, cache, updated)
        actions = [
            {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
            {"t": 0.9, "type": "type", "text": "/settings"},
            {"t": 1.5, "type": "key", "name": "Enter"},
            {"t": 2.1, "type": "wheel", "x": 900, "y": 600, "dy": -480},
            {"t": 2.5, "type": "tap", "key": "teams-notify-channels-switch", "wait_s": 10},
            {"t": 3.2, "type": "tap", "key": "settings-back", "wait_s": 10},
            {"t": 3.8, "type": "tap", "key": "teams-channels-toggle", "wait_s": 10},
            {"t": 4.2, "type": "tap", "key": f"teams-channel-{CHANNEL}", "wait_s": 10},
            {"t": 5.2, "type": "tap", "key": "teams-channel-follow", "wait_s": 10},
            {"t": 13.0, "type": "mark", "name": "rules"},
        ]
        fx.run_case(
            "08-channel-rule-off",
            actions,
            syn, cache, outbound, OUT,
            extra_env={"OPENTEAMS_RUNE_SYNTHETIC_CHANNEL_POLL_MS": "150"},
        )
        worker.join(timeout=2)
        assert notifications(outbound) == [], notifications(outbound)
        state = follow_state(cache)
        assert state["channels"][CHANNEL] == ["post-1", "post-2"], state
        print("PASS Followed channels off suppresses channel notifications while keeping seen posts")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        fx.graph_fixture(syn, "create-post", post("post-subject", "Synthetic User", "<p>Hello channel</p>", subject="Release plan"))
        outbound.write_text("")
        tree = fx.run_case(
            "09-subject",
            open_channel() + [
                {"t": 1.9, "type": "click", "key": "teams-channel-subject", "wait_s": 10},
                {"t": 2.2, "type": "type", "text": "Release plan"},
                {"t": 2.6, "type": "click", "key": "teams-channel-composer", "wait_s": 10},
                {"t": 2.9, "type": "type", "text": "Hello channel"},
                {"t": 3.7, "type": "tap", "key": "teams-channel-send", "wait_s": 10},
                {"t": 4.8, "type": "mark", "name": "subject"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-channel-post-subject-post-subject" in keys and "Release plan" in text, text
        post_call = [row for row in fx.graph_calls(outbound) if row["method"] == "POST"]
        assert post_call == [{
            "type": "graph",
            "method": "POST",
            "url": POST_URL,
            "authorization": "Bearer synthetic-graph",
            "body": {"subject": "Release plan", "body": {"contentType": "html", "content": "<p>Hello channel</p>"}},
        }], post_call
        print("PASS a channel post with a subject sends the Graph subject and shows it")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        html = "<p>Starts at 10</p>"
        subject = "Maintenance"
        digest = hashlib.sha256("\n".join(["synthetic-account", TEAM, CHANNEL, html, subject]).encode()).hexdigest()[:32]
        content = f'<attachment id="{digest}"></attachment>{html}'
        fx.graph_fixture(syn, "create-post", post("post-announcement", "Synthetic User", content, subject=subject, announcement=True))
        outbound.write_text("")
        tree = fx.run_case(
            "10-announcement",
            open_channel() + [
                {"t": 1.9, "type": "click", "key": "teams-channel-subject", "wait_s": 10},
                {"t": 2.2, "type": "type", "text": subject},
                {"t": 2.6, "type": "tap", "key": "teams-channel-announcement", "wait_s": 10},
                {"t": 3.0, "type": "click", "key": "teams-channel-composer", "wait_s": 10},
                {"t": 3.3, "type": "type", "text": "Starts at 10"},
                {"t": 4.2, "type": "tap", "key": "teams-channel-send", "wait_s": 10},
                {"t": 5.4, "type": "mark", "name": "announcement"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-channel-post-subject-post-announcement" in keys and "teams-channel-post-announcement-post-announcement" in keys, keys
        assert "Announcement" in text and "Maintenance" in text, text
        post_call = [row for row in fx.graph_calls(outbound) if row["method"] == "POST"]
        assert post_call == [{
            "type": "graph",
            "method": "POST",
            "url": POST_URL,
            "authorization": "Bearer synthetic-graph",
            "body": {
                "subject": subject,
                "body": {"contentType": "html", "content": content},
                "attachments": [{
                    "id": digest,
                    "contentType": "application/vnd.microsoft.teams.messaging-announcementBanner",
                    "content": json.dumps({"title": subject}, separators=(",", ":")),
                }],
            },
        }], post_call
        print("PASS an announcement post sends the documented Graph banner attachment and renders it")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        fx.graph_fixture(syn, "create-post", post("post-plain", "Synthetic User", "<p>Plain post</p>"))
        outbound.write_text("")
        tree = fx.run_case(
            "11-announcement-needs-subject",
            open_channel() + [
                {"t": 1.9, "type": "tap", "key": "teams-channel-announcement", "wait_s": 10},
                {"t": 2.6, "type": "click", "key": "teams-channel-composer", "wait_s": 10},
                {"t": 2.9, "type": "type", "text": "Plain post"},
                {"t": 3.8, "type": "tap", "key": "teams-channel-send", "wait_s": 10},
                {"t": 4.9, "type": "mark", "name": "plain"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-channel-post-post-plain" in keys and "Plain post" in text, text
        post_call = [row for row in fx.graph_calls(outbound) if row["method"] == "POST"]
        assert post_call == [{
            "type": "graph",
            "method": "POST",
            "url": POST_URL,
            "authorization": "Bearer synthetic-graph",
            "body": {"body": {"contentType": "html", "content": "<p>Plain post</p>"}},
        }], post_call
        print("PASS the announcement toggle stays off without a subject and posts plain")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        fx.graph_fixture(syn, "create-post", post("post-cleared", "Synthetic User", "<p>Cleared</p>"))
        outbound.write_text("")
        tree = fx.run_case(
            "12-announcement-cleared-subject",
            open_channel() + [
                {"t": 1.9, "type": "click", "key": "teams-channel-subject", "wait_s": 10},
                {"t": 2.2, "type": "type", "text": "Temporary"},
                {"t": 2.6, "type": "tap", "key": "teams-channel-announcement", "wait_s": 10},
                {"t": 3.1, "type": "click", "key": "teams-channel-subject", "wait_s": 10},
                {"t": 3.4, "type": "key", "name": "a", "cmd": True},
                {"t": 3.6, "type": "key", "name": "Backspace"},
                {"t": 4.0, "type": "click", "key": "teams-channel-composer", "wait_s": 10},
                {"t": 4.3, "type": "type", "text": "Cleared"},
                {"t": 5.2, "type": "tap", "key": "teams-channel-send", "wait_s": 10},
                {"t": 6.3, "type": "mark", "name": "cleared"},
            ],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-channel-post-post-cleared" in keys and "Cleared" in text, text
        post_call = [row for row in fx.graph_calls(outbound) if row["method"] == "POST"]
        assert post_call == [{
            "type": "graph",
            "method": "POST",
            "url": POST_URL,
            "authorization": "Bearer synthetic-graph",
            "body": {"body": {"contentType": "html", "content": "<p>Cleared</p>"}},
        }], post_call
        print("PASS clearing the subject after enabling announcement posts plain")

    print("ALL CHANNEL POSTS E2E CHECKS PASSED (12/12)")


if __name__ == "__main__":
    main()
