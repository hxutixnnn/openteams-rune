import json
import os
import pathlib
import sys
import tempfile

sys.dont_write_bytecode = True
import teams_drafts_e2e as drafts
import teams_own_status_e2e as status
import teams_reply_e2e as reply

OUT = pathlib.Path(os.environ.get("SLASH_PROOF_OUT", "target/slash-proof"))


def events(path):
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def keys(tree):
    return {element.get("key") for element in tree.get("elements", []) if element.get("key")}


def text(tree):
    return " ".join((element.get("text") or "") for element in tree.get("elements", []))


def command_actions(command, pointer=False, dispatch=True):
    actions = [
        {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
        {"t": 0.9, "type": "type", "text": command},
    ]
    if not dispatch:
        actions.append({"t": 1.8, "type": "mark", "name": "command-complete"})
        return actions
    if pointer:
        actions.append({"t": 1.8, "type": "tap", "key": "teams-slash-" + command[1:], "wait_s": 10})
    else:
        actions.append({"t": 1.8, "type": "key", "name": "Enter"})
    actions.append({"t": 3.0, "type": "mark", "name": "command-complete"})
    return actions


def draft_actions(name, actions):
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache = root / "syn", root / "cache"
        cache.mkdir()
        drafts.seed(syn, cache)
        outbound = root / "outbound.jsonl"
        tree = drafts.run_case(name, actions, syn, cache, outbound)
        return tree, events(outbound)


def draft_case(name, command, pointer=False, submit=False, dispatch=True):
    actions = command_actions(command, pointer, dispatch)
    if submit:
        actions = [
            {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
            {"t": 0.9, "type": "type", "text": command},
            {"t": 1.8, "type": "tap", "key": "submit", "wait_s": 10},
            {"t": 3.0, "type": "mark", "name": "command-complete"},
        ]
    return draft_actions(name, actions)


def presence_case(name, command, expected, pointer=False):
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache = root / "syn", root / "cache"
        status.prepare(syn, cache, expected)
        outbound = root / "outbound.jsonl"
        tree = reply.run_case(name, command_actions(command, pointer), syn, cache, outbound)
        calls = events(outbound)
        writes = [call for call in calls if call.get("type") == "own_status" and call.get("method") == "PUT"]
        assert writes, (name, calls)
        assert writes[-1]["body"] == {"availability": expected}, writes[-1]
        assert not [call for call in calls if call.get("text", "").startswith(command)], calls
        assert "Status updated" in text(tree), text(tree)
        print(f"PASS {name}: {command} updates presence through the existing transport", flush=True)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    drafts.OUT = OUT
    reply.OUT = OUT

    tree, calls = draft_case("01-filter", "/a", dispatch=False)
    available = keys(tree)
    assert "teams-slash-popover" in available, sorted(key for key in available if "slash" in key)
    assert "teams-slash-available" in available and "teams-slash-away" in available
    assert "teams-slash-busy" not in available
    assert not [call for call in calls if call.get("text", "").startswith("/a")]
    print("PASS slash popover filters commands without sending the draft", flush=True)

    tree, calls = draft_case("02-search", "/search")
    assert "teams-search-input" in keys(tree), sorted(key for key in keys(tree) if "search" in key)
    assert not [call for call in calls if call.get("text") == "/search"]
    print("PASS /search opens the Teams search inspector", flush=True)

    tree, calls = draft_case("03-new-chat", "/new-chat")
    assert "new-chat-query" in keys(tree), sorted(key for key in keys(tree) if "new-chat" in key)
    assert not [call for call in calls if call.get("text") == "/new-chat"]
    print("PASS /new-chat opens the new-chat composer", flush=True)

    tree, calls = draft_case("04-settings", "/settings")
    assert "settings-page" in keys(tree), sorted(key for key in keys(tree) if "settings" in key)
    assert not [call for call in calls if call.get("text") == "/settings"]
    print("PASS /settings opens Settings", flush=True)

    tree, calls = draft_case("05-unknown", "/not-a-command", submit=True)
    sent = [call for call in calls if call.get("text") == "/not-a-command"]
    assert len(sent) == 1, calls
    print("PASS unknown slash text remains a normal message", flush=True)

    presence_case("06-available-keyboard", "/available", "Available")
    presence_case("07-dnd-pointer", "/dnd", "DoNotDisturb", pointer=True)

    tree, _ = draft_actions("08-escape-stays-dismissed", [
        {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
        {"t": 0.9, "type": "type", "text": "/a"},
        {"t": 1.5, "type": "key", "name": "Escape"},
        {"t": 1.8, "type": "key", "name": "Left"},
        {"t": 2.2, "type": "mark", "name": "dismissed"},
    ])
    assert "teams-slash-popover" not in keys(tree), sorted(key for key in keys(tree) if "slash" in key)
    print("PASS Escape keeps the slash popover dismissed across non-text keys", flush=True)
    print("ALL SLASH E2E CHECKS PASSED (8/8)", flush=True)


if __name__ == "__main__":
    main()
