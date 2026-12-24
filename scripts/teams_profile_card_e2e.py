#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import sys
import tempfile
import time

sys.dont_write_bytecode = True
import teams_reply_e2e as harness
import teams_own_status_e2e as status
from teams_avatars_e2e import png_bytes
from teams_new_chat_e2e import ADA, SAM, save
from teams_search_e2e import all_text, keys_of

OUT = pathlib.Path(os.environ.get("PROFILE_CARD_PROOF_OUT", "target/profile-card-proof"))
URL = "https://substrate.office.com/searchservice/api/v2/query"
LETTERS_ADA = "8:orgid:00000000-0000-0000-0000-00000000000a"
PRESENCE_URL = "https://teams.cloud.microsoft/api/ups/emea/v1/presence/getpresence/"
ALLOWED_RECORDS = {
    ("chat_settings", None, None),
    ("reaction_window", None, None),
    ("media_discovery", "POST", "https://teams.microsoft.com/api/authsvc/v1.0/authz"),
    ("own_status", "POST", PRESENCE_URL),
    ("server_search", "POST", URL),
}
CASES = ("message", "inspector", "normalized", "partial", "missing", "error", "invalid", "reopen", "close")


def correct():
    return {
        "MRI": ADA,
        "DisplayName": "Ada Example",
        "EmailAddresses": ["ada@example.test"],
        "JobTitle": "Design Lead",
        "Department": "Design",
        "CompanyName": "Contoso",
        "OfficeLocation": "Warsaw",
        "Phones": [{"Number": "+48 100 200 300"}, {"Number": 42}, {"Type": "mobile"}],
    }


def wrong():
    return {
        "MRI": SAM,
        "DisplayName": "Ada Example",
        "EmailAddresses": ["wrong@example.test"],
        "JobTitle": "Wrong Person",
    }


def response(sources):
    return {"EntitySets": [{"EntityType": "People", "ResultSets": [{
        "Results": [{"Id": f"People-{index}", "Source": source} for index, source in enumerate(sources)],
    }]}]}


def prepare(syn, cache, case):
    status.prepare(syn, cache, "peer")
    target = LETTERS_ADA if case == "normalized" else ADA
    if target != ADA:
        for path in list(syn.rglob("*.json")) + list(cache.rglob("*.json")):
            text = path.read_text()
            if ADA in text:
                path.write_text(text.replace(ADA, target))
    photo_key = f"photo:{target.removeprefix('8:orgid:')}"
    save(cache, "avatars.json", {photo_key: {"fetched_at": int(time.time()), "failed": False}})
    images = cache / "images"
    images.mkdir(exist_ok=True)
    (images / hashlib.sha256(photo_key.encode()).hexdigest()).write_bytes(png_bytes())
    if case == "error":
        (syn / "search-People-0.json").write_text("{}")
        return
    if case == "message":
        sources = [wrong(), correct()]
    elif case == "missing":
        sources = [wrong()]
    elif case == "partial":
        sources = [dict(correct(), JobTitle={"text": "Wrong shape"}, Phones=["+48 100 200 300"])]
    elif case == "normalized":
        sources = [dict(correct(), MRI=f"  {target.removeprefix('8:orgid:').upper()}  ")]
    else:
        sources = [correct()]
    (syn / "search-People-0.json").write_text(json.dumps(response(sources)))


def actions(case):
    if case == "inspector":
        key = "teams-person-avatar-Ada Example"
    elif case == "invalid":
        key = "teams-person-avatar-Synthetic User"
    else:
        key = "teams-avatar"
    events = [{"t": 1.0, "type": "click", "key": key, "wait_s": 10}]
    if case in ("close", "reopen"):
        events.append({"t": 2.2, "type": "click", "key": "teams-profile-card-close", "wait_s": 10})
    if case == "reopen":
        events.append({"t": 3.0, "type": "click", "key": key, "wait_s": 10})
    events.append({"t": 4.4 if case == "reopen" else 3.6, "type": "mark", "name": case})
    return events


def check_request(records, expected):
    for record in records:
        signature = (record.get("type"), record.get("method"), record.get("url"))
        assert signature in ALLOWED_RECORDS, record
    calls = [record for record in records if record.get("type") == "server_search"]
    assert len(calls) == expected, calls
    for call in calls:
        assert call["method"] == "POST" and call["url"] == URL, call
        entity, = call["body"]["entityRequests"]
        assert entity["entityType"] == "People", entity
        assert entity["query"] == {"queryString": "Ada Example", "displayQueryString": "Ada Example"}, entity
        for field in ("MRI", "DisplayName", "EmailAddresses", "JobTitle", "Department", "CompanyName", "OfficeLocation", "Phones"):
            assert field in entity["fields"], (field, entity["fields"])


def run(case):
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache = root / "server", root / "cache"
        prepare(syn, cache, case)
        outbound = OUT / f"{case}.jsonl"
        outbound.write_text("")
        tree = harness.run_case(case, actions(case), syn, cache, outbound)
        records = [json.loads(line) for line in outbound.read_text().splitlines() if line.strip()]
        expected_requests = 0 if case == "invalid" else 2 if case == "reopen" else 1
        check_request(records, expected_requests)
        keys, text = keys_of(tree), all_text(tree)
        by_key = {element.get("key"): element.get("text") for element in tree["elements"] if element.get("key")}
        if case == "invalid":
            key = "teams-person-avatar-Synthetic User"
            assert key in keys, keys
            avatar = next(element for element in tree["elements"] if element.get("key") == key)
            assert avatar.get("role") != "button" and not avatar.get("help"), avatar
            assert "teams-profile-card" not in keys, keys
            assert "teams-status-dialog" not in keys, keys
            print(f"PASS {case}: invalid avatar is inert and read-only", flush=True)
            return
        if case == "close":
            assert "teams-profile-card" not in keys, keys
            assert "teams-status-dialog" not in keys, keys
            print(f"PASS {case}: read-only profile card", flush=True)
            return
        assert "teams-profile-card" in keys, keys
        assert by_key.get("teams-profile-card-name") == "Ada Example", by_key
        assert by_key.get("teams-profile-card-presence") == "Do not disturb", by_key
        assert "teams-status-dialog" not in keys, keys
        card_buttons = []
        for element in tree["elements"]:
            path = str(element.get("path", ""))
            if element.get("role") == "button" and ("/teams-profile-card/" in path or path.endswith("/teams-profile-card")):
                card_buttons.append(element.get("key"))
        assert card_buttons == ["teams-profile-card-close", "teams-profile-watch"], card_buttons
        if case == "message":
            expected = {
                "teams-profile-card-title": "Design Lead",
                "teams-profile-card-department": "Design",
                "teams-profile-card-company": "Contoso",
                "teams-profile-card-location": "Warsaw",
                "teams-profile-card-email": "ada@example.test",
                "teams-profile-card-phones": "+48 100 200 300",
                "teams-profile-card-note": "Testing & writing",
                "teams-profile-card-office": "Back tomorrow",
            }
            for key, value in expected.items():
                assert by_key.get(key) == value, (key, by_key.get(key), value)
            assert "Wrong Person" not in text and "wrong@example.test" not in text, text
            avatar = next(element for element in tree["elements"] if element.get("key") == "teams-avatar")
            assert avatar.get("label") == "Profile photo", avatar
            assert avatar.get("help") == "View Ada Example's profile", avatar
        elif case in ("inspector", "normalized", "reopen"):
            assert by_key.get("teams-profile-card-title") == "Design Lead", by_key
        elif case == "partial":
            assert by_key.get("teams-profile-card-email") == "ada@example.test", by_key
            assert "teams-profile-card-title" not in keys and "teams-profile-card-phones" not in keys, keys
            assert "teams-profile-card-error" not in keys and "teams-profile-card-empty" not in keys, keys
        elif case == "missing":
            assert by_key.get("teams-profile-card-empty") == "No additional profile details found.", by_key
            assert "teams-profile-card-error" not in keys, keys
        elif case == "error":
            assert by_key.get("teams-profile-card-error") == "Teams search returned an invalid response.", by_key
        print(f"PASS {case}: read-only profile card", flush=True)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    harness.OUT = OUT
    for case in CASES:
        run(case)
    print("ALL PROFILE CARD E2E CHECKS PASSED (9/9)")
