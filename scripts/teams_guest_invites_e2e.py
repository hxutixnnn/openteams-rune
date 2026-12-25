#!/usr/bin/env python3
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("GUEST_INVITES_PROOF_OUT", "target/guest-invites-proof"))
CHAT = "chat-guest-invites"
INVITE_URL = "https://graph.microsoft.com/v1.0/invitations"
REDEEM = "https://login.microsoftonline.com/redeem?rd=https%3A%2F%2Finvitations.microsoft.com%2Fredeem%2Ftoken"


def fixture(root, status=201):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(CHAT, "Guest Invite Proof")]
    messages = {CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Hello</p>")]}
    fx.seed(syn, cache, chats, messages)
    (syn / "contacts-0.json").write_text(json.dumps({"value": []}))
    (syn / "graph-invitation.json").write_text(json.dumps({
        "status": status,
        "body": {"id": "invitation-1", "inviteRedeemUrl": REDEEM,
                 "invitedUserEmailAddress": "guest@example.test", "status": "PendingAcceptance"},
    }))
    return syn, cache, outbound


def graph(outbound):
    return fx.graph_calls(outbound)


def external(path):
    if not path.exists():
        return []
    return [{"kind": row.get("kind"), "url": row.get("url")} for row in map(json.loads, [line for line in path.read_text().splitlines() if line.strip()])]


def open_invite(email=None):
    actions = [
        {"t": 0.5, "type": "tap", "key": "teams-contacts", "wait_s": 10},
        {"t": 1.0, "type": "tap", "key": "teams-guest-invite", "wait_s": 10},
    ]
    if email is not None:
        actions += [
            {"t": 1.5, "type": "click", "key": "teams-guest-email", "wait_s": 10},
            {"t": 1.7, "type": "type", "text": email, "every": 0.01},
        ]
    return actions


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    body = {"invitedUserEmailAddress": "guest@example.test",
            "inviteRedirectUrl": "https://teams.microsoft.com/", "sendInvitationMessage": False}
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        outbound.write_text("")
        ext = root / "external.jsonl"
        tree = fx.run_case(
            "01-invite-and-copy",
            open_invite("guest@example.test") + [
                {"t": 2.7, "type": "tap", "key": "teams-guest-submit", "wait_s": 10},
                {"t": 3.8, "type": "tap", "key": "teams-guest-copy", "wait_s": 10},
                {"t": 4.5, "type": "mark", "name": "copied"},
            ],
            syn, cache, outbound, OUT,
            extra_env={"HARNESS_OPEN_EXTERNAL_LOG": str(ext)},
        )
        assert graph(outbound) == [{"type": "graph", "method": "POST", "url": INVITE_URL,
                                    "authorization": "Bearer synthetic-graph", "body": body}], graph(outbound)
        labels = {e.get("key"): e.get("text") for e in tree["elements"] if e.get("key")}
        text = fx.all_text(tree)
        assert labels.get("teams-guest-redeem-url") == REDEEM, labels
        assert "directory" in text and "does not send" in text and "Invitation created for guest@example.test" in text, text[:600]
        assert external(ext) == [{"kind": "copy", "url": REDEEM}], external(ext)
        print("PASS guest invite posts the exact Graph body, shows the warning and copies the returned redeem URL", flush=True)

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        outbound.write_text("")
        tree = fx.run_case(
            "02-invalid-email",
            open_invite("not-an-email") + [
                {"t": 2.5, "type": "tap", "key": "teams-guest-submit", "wait_s": 10},
                {"t": 3.3, "type": "mark", "name": "invalid"},
            ],
            syn, cache, outbound, OUT,
        )
        labels = {e.get("key"): e.get("text") for e in tree["elements"] if e.get("key")}
        assert graph(outbound) == []
        assert labels.get("teams-guest-error") == "Enter a valid email address.", labels
        assert "teams-guest-redeem-url" not in labels
        print("PASS invalid guest email stays local with a clear error", flush=True)

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root, status=403)
        outbound.write_text("")
        tree = fx.run_case(
            "03-rejected",
            open_invite("guest@example.test") + [
                {"t": 2.7, "type": "tap", "key": "teams-guest-submit", "wait_s": 10},
                {"t": 3.7, "type": "mark", "name": "rejected"},
            ],
            syn, cache, outbound, OUT,
        )
        labels = {e.get("key"): e.get("text") for e in tree["elements"] if e.get("key")}
        assert len(graph(outbound)) == 1
        assert labels.get("teams-guest-error") == "Teams HTTP 403", labels
        assert "teams-guest-redeem-url" not in labels and "Invitation created" not in fx.all_text(tree)
        print("PASS a rejected invitation shows the Graph error without a false success", flush=True)

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = fixture(root)
        outbound.write_text("")
        tree = fx.run_case(
            "04-cancel",
            open_invite("guest@example.test") + [
                {"t": 2.4, "type": "tap", "key": "teams-guest-cancel", "wait_s": 10},
                {"t": 3.1, "type": "mark", "name": "cancelled"},
            ],
            syn, cache, outbound, OUT,
        )
        assert graph(outbound) == [] and "teams-guest-panel" not in fx.keys_of(tree)
        print("PASS cancelling the guest invite form creates nothing", flush=True)

    print("ALL GUEST INVITES E2E CHECKS PASSED (4/4)")


if __name__ == "__main__":
    main()
