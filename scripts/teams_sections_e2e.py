import json
import os
import pathlib
import sys
import tempfile

sys.dont_write_bytecode = True
import teams_chat_controls_e2e as harness
from teams_pin_fixtures import ALPHA, BETA, FOLDERS, result, sid

OUT = pathlib.Path(os.environ.get("SECTIONS_PROOF_OUT", "target/sections-proof"))
ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"


def folder(folder_id, name, folder_type, chat_ids):
    return {"id": folder_id, "name": name, "folderType": folder_type, "chat_ids": chat_ids}


def initial_folders():
    deleted = folder("folder-deleted", "Deleted Section", "UserCreated", [])
    deleted["isDeleted"] = True
    return [
        folder("fav", "Favorites", "Favorites", []),
        folder("folder-a", "Project Alpha", "UserCreated", [ALPHA]),
        folder("folder-b", "Empty Beta", "UserCreated", []),
        deleted,
    ]


def raw(folders, version=13):
    return {
        "folderHierarchyVersion": version,
        "conversationFolders": [
            {
                "id": item["id"],
                "name": item["name"],
                "folderType": item["folderType"],
                "isDeleted": item.get("isDeleted", False),
                "conversationFolderItems": [
                    {"conversationId": chat_id, "itemType": "Conversation"}
                    for chat_id in item["chat_ids"]
                ],
            }
            for item in folders
        ],
    }


def prepare(root, folders):
    syn, cache = root / "syn", root / "cache"
    cache.mkdir(parents=True)
    harness.seed(syn, cache)
    (syn / "folders.json").write_text(json.dumps(folders))
    envelope = {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": folders}
    (cache / "folders.json").write_text(json.dumps(envelope))
    result(syn, "favorites", raw(folders))
    result(syn, "alerts-0", {"conversations": []})
    return syn, cache


def run(name, folders, actions, op=None, response=None, status=200, archived=()):
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache = prepare(root, folders)
        if archived:
            chats = json.loads((syn / "chats.json").read_text())
            for chat in chats:
                chat["archived"] = chat["id"] in archived
            (syn / "chats.json").write_text(json.dumps(chats))
            envelope = json.loads((cache / "chats.json").read_text())
            envelope["payload"] = chats
            (cache / "chats.json").write_text(json.dumps(envelope))
        if op:
            result(syn, "before-" + op, raw(folders))
            result(syn, op, response, status)
        wire = root / "outbound.jsonl"
        wire.write_text("")
        tree = harness.run_case(name, actions, syn, cache, wire)
        records = [json.loads(line) for line in wire.read_text().splitlines() if line.strip()]
        cached = json.loads((cache / "folders.json").read_text())["payload"]
        return tree, records, cached


def keys(tree):
    return {element.get("key") for element in tree.get("elements", []) if element.get("key")}


def text(tree):
    return " ".join((element.get("text") or "") for element in tree.get("elements", []))


def vertical(tree):
    return {element["key"]: element["rect"][1] for element in tree["elements"] if element.get("key")}


def one(records, kind):
    matching = [record for record in records if record.get("type") == kind]
    assert len(matching) == 1, (kind, matching)
    return matching[0]


def click(t, key, secondary=False):
    action = {"t": t, "type": "click", "key": key, "wait_s": 10}
    if secondary:
        action["button"] = "secondary"
    return action


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    harness.OUT = OUT
    folders = initial_folders()

    tree, _, _ = run("01-section-headers", folders, [{"t": 0.8, "type": "mark", "name": "headers"}])
    available = keys(tree)
    assert "teams-section-header-folder-a" in available, sorted(key for key in available if "section" in key)
    assert "teams-section-header-folder-b" in available, sorted(key for key in available if "section" in key)
    assert "teams-section-header-folder-deleted" not in available, available
    y = vertical(tree)
    assert y["teams-section-header-folder-a"] < y["ib-" + sid(ALPHA)] < y["teams-section-header-folder-b"] < y["ib-" + sid(BETA)], y
    print("PASS custom headers include empty sections and preserve chat order", flush=True)

    created = folders + [folder("folder-new", "Empty Section", "UserCreated", [])]
    tree, records, cached = run(
        "02-create-section",
        folders,
        [
            click(0.5, "teams-new-section"),
            click(0.9, "popup-field-input"),
            {"t": 1.2, "type": "type", "text": "Empty Section"},
            click(2.0, "popup-item-save-section"),
            {"t": 3.2, "type": "mark", "name": "created"},
        ],
        "create_section",
        raw(created),
    )
    call = one(records, "create_section")
    assert call["method"] == "POST" and call["url"] == FOLDERS, call
    assert call["body"]["folderHierarchyVersion"] == 13, call
    assert call["body"]["folderName"] == "Empty Section", call
    assert call["body"]["actions"] == [{"action": "AddFolder"}], call
    assert "teams-section-header-folder-new" in keys(tree), text(tree)
    assert any(item["id"] == "folder-new" and item["name"] == "Empty Section" for item in cached), cached
    print("PASS create sends AddFolder and shows the confirmed empty section", flush=True)

    tree, records, cached = run(
        "03-rename-section",
        folders,
        [
            click(0.5, "teams-section-header-folder-a", secondary=True),
            click(0.9, "popup-item-rename-section"),
            click(1.2, "popup-field-input"),
            {"t": 1.5, "type": "key", "name": "a", "cmd": True},
            {"t": 1.7, "type": "type", "text": "Renamed Section"},
            click(2.5, "popup-item-save-section"),
            {"t": 3.7, "type": "mark", "name": "renamed"},
        ],
        "rename_section",
        status=204,
    )
    call = one(records, "rename_section")
    assert call["method"] == "PUT" and call["url"].startswith(FOLDERS.split("?")[0] + "/folder-a?"), call
    assert call["body"]["id"] == "folder-a" and call["body"]["folderName"] == "Renamed Section", call
    assert call["body"]["folderHierarchyVersion"] == 13, call
    assert "Renamed Section" in text(tree) and "Project Alpha" not in text(tree), text(tree)
    assert any(item["id"] == "folder-a" and item["name"] == "Renamed Section" for item in cached), cached
    print("PASS rename uses the folder item PUT and refreshes the header", flush=True)

    tree, records, cached = run(
        "04-move-section",
        folders,
        [
            click(0.5, "ib-" + sid(ALPHA), secondary=True),
            click(0.9, "popup-item-move-section"),
            click(1.3, "popup-item-section:folder-b"),
            {"t": 3.0, "type": "mark", "name": "moved"},
        ],
        "move_section",
        status=204,
    )
    call = one(records, "move_section")
    assert call["method"] == "POST" and call["url"] == FOLDERS, call
    assert call["body"]["actions"] == [
        {"action": "AddItem", "folderId": "folder-b", "itemId": ALPHA, "itemIndex": 0},
        {"action": "RemoveItem", "folderId": "folder-a", "itemId": ALPHA},
    ], call
    y = vertical(tree)
    assert y["teams-section-header-folder-b"] < y["ib-" + sid(ALPHA)], y
    by_id = {item["id"]: item for item in cached}
    assert ALPHA in by_id["folder-b"]["chat_ids"] and ALPHA not in by_id["folder-a"]["chat_ids"], cached
    print("PASS move sends destination AddItem then source RemoveItem", flush=True)

    tree, records, cached = run(
        "05-remove-from-section",
        folders,
        [
            click(0.5, "ib-" + sid(ALPHA), secondary=True),
            click(0.9, "popup-item-move-section"),
            click(1.3, "popup-item-section:"),
            {"t": 3.0, "type": "mark", "name": "removed"},
        ],
        "move_section",
        status=204,
    )
    call = one(records, "move_section")
    assert call["body"]["actions"] == [{"action": "RemoveItem", "folderId": "folder-a", "itemId": ALPHA}], call
    assert all(ALPHA not in item["chat_ids"] for item in cached if item["folderType"] == "UserCreated"), cached
    print("PASS No section removes the chat with RemoveItem", flush=True)

    tree, records, cached = run(
        "06-delete-section",
        folders,
        [
            click(0.5, "teams-section-header-folder-b", secondary=True),
            click(0.9, "popup-item-delete-section"),
            {"t": 3.0, "type": "mark", "name": "deleted"},
        ],
        "delete_section",
        status=204,
    )
    call = one(records, "delete_section")
    assert call["method"] == "DELETE" and call["url"].startswith(FOLDERS.split("?")[0] + "/folder-b?"), call
    assert call["body"]["folderHierarchyVersion"] == 13, call
    assert "teams-section-header-folder-b" not in keys(tree), text(tree)
    assert all(item["id"] != "folder-b" for item in cached), cached
    print("PASS delete uses the folder item DELETE and removes the confirmed section", flush=True)

    tree, _, _ = run(
        "07-archived-keeps-sections",
        folders,
        [{"t": 0.8, "type": "mark", "name": "archived"}],
        archived={BETA},
    )
    available = keys(tree)
    assert "inbox-archived-header" in available, sorted(key for key in available if "archiv" in key)
    assert "teams-section-header-folder-a" in available, available
    assert "teams-section-header-folder-b" in available, available
    print("PASS Archived rows do not disable custom section headers", flush=True)

    tree, records, cached = run(
        "08-create-conflict",
        folders,
        [
            click(0.5, "teams-new-section"),
            click(0.9, "popup-field-input"),
            {"t": 1.2, "type": "type", "text": "Conflict Section"},
            click(2.0, "popup-item-save-section"),
            {"t": 3.2, "type": "mark", "name": "conflict"},
        ],
        "create_section",
        raw(folders),
        status=412,
    )
    call = one(records, "create_section")
    assert call["body"]["folderName"] == "Conflict Section", call
    assert "Teams did not confirm the section change." in text(tree), text(tree)
    assert all(item["name"] != "Conflict Section" for item in cached), cached
    print("PASS a hierarchy conflict does not cache an unconfirmed section", flush=True)

    print("ALL SECTIONS E2E CHECKS PASSED (8/8)", flush=True)


if __name__ == "__main__":
    main()
