#!/usr/bin/env python3
import hashlib
import json
import os
import pathlib
import sys
import tempfile
import threading
import time

sys.dont_write_bytecode = True
import teams_reply_e2e as harness
import teams_own_status_e2e as status
from teams_avatars_e2e import png_bytes
from teams_new_chat_e2e import ADA, SAM, save
from teams_search_e2e import all_text, keys_of

OUT = pathlib.Path(os.environ.get("PROFILE_CARD_PROOF_OUT", "target/profile-card-proof"))
URL = "https://substrate.office.com/searchservice/api/v2/query"
GRAPH = "https://graph.microsoft.com/v1.0/users/"
SELECT = "id,displayName,mail,userPrincipalName,jobTitle,department,companyName,officeLocation,businessPhones,mobilePhone"
LETTERS_ADA = "8:orgid:00000000-0000-0000-0000-00000000000a"
PRESENCE_URL = "https://teams.cloud.microsoft/api/ups/emea/v1/presence/getpresence/"
OLD_GROUP = "19:previous@thread.v2"
ALLOWED_RECORDS = {
    ("chat_settings", None, None),
    ("reaction_window", None, None),
    ("media_discovery", "POST", "https://teams.microsoft.com/api/authsvc/v1.0/authz"),
    ("own_status", "POST", PRESENCE_URL),
    ("server_search", "POST", URL),
}
CASES = ("message", "inspector", "normalized", "partial", "missing", "error", "invalid", "reopen", "close",
         "graph-success", "restricted", "wrong-id", "fallback", "retry", "stale")
EXPECTED = {
    "invalid": (0, 0), "reopen": (0, 2), "graph-success": (1, 0), "restricted": (1, 0),
    "wrong-id": (1, 1), "fallback": (1, 1), "retry": (0, 2),
}


def oid(person):
    return person.removeprefix("8:orgid:")


def graph_url(person):
    return GRAPH + oid(person) + "?$select=" + SELECT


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


def graph_body(person=ADA, name="Ada Graph", title="Graph Lead"):
    return {
        "id": oid(person), "displayName": name, "mail": "ada.graph@example.test",
        "jobTitle": title, "department": "Platform", "companyName": "Graph Co",
        "officeLocation": "Remote", "businessPhones": ["+1 555 0100"], "mobilePhone": "+1 555 0101",
    }


def response(sources):
    return {"EntitySets": [{"EntityType": "People", "ResultSets": [{
        "Results": [{"Id": f"People-{index}", "Source": source} for index, source in enumerate(sources)],
    }]}]}


def graph_fixture(syn, body=None, status_code=200):
    path = syn / "profile-user.json"
    tmp = syn / "profile-user.json.tmp"
    tmp.write_text(json.dumps({"status": status_code, "body": body or {}}))
    os.replace(tmp, path)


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
    if case == "graph-success":
        graph_fixture(syn, graph_body())
        return
    if case == "restricted":
        graph_fixture(syn, {"id": oid(ADA), "displayName": "Ada Restricted"})
        return
    if case == "wrong-id":
        graph_fixture(syn, graph_body(SAM, "Ada Example", "Wrong Person"))
        (syn / "search-People-0.json").write_text(json.dumps(response([correct()])))
        return
    if case == "fallback":
        graph_fixture(syn, status_code=403)
        (syn / "search-People-0.json").write_text(json.dumps(response([correct()])))
        return
    if case == "retry":
        (syn / "search-People-0.json").write_text("{}")
        return
    if case == "stale":
        graph_fixture(syn, graph_body(ADA, "Ada Example", "Stale Ada"))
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
    if case == "retry":
        return [
            {"t": 1.0, "type": "click", "key": key, "wait_s": 10},
            {"t": 1.9, "type": "click", "key": "teams-profile-card-close", "wait_s": 10},
            {"t": 2.7, "type": "click", "key": key, "wait_s": 10},
            {"t": 4.1, "type": "mark", "name": case},
        ]
    if case == "stale":
        sid = "ib-ses_teams" + hashlib.sha256(OLD_GROUP.encode()).hexdigest()[:24]
        return [
            {"t": 1.0, "type": "click", "key": key, "wait_s": 10},
            {"t": 1.4, "type": "click", "key": "teams-profile-card-close", "wait_s": 10},
            {"t": 1.9, "type": "tap", "key": sid, "wait_s": 10},
            {"t": 2.8, "type": "click", "key": key, "wait_s": 10},
            {"t": 7.0, "type": "mark", "name": case},
        ]
    events = [{"t": 1.0, "type": "click", "key": key, "wait_s": 10}]
    if case in ("close", "reopen"):
        events.append({"t": 2.2, "type": "click", "key": "teams-profile-card-close", "wait_s": 10})
    if case == "reopen":
        events.append({"t": 3.0, "type": "click", "key": key, "wait_s": 10})
    events.append({"t": 4.4 if case == "reopen" else 3.6, "type": "mark", "name": case})
    return events


def check_request(records, expected_graph, expected_search, graph_person=ADA):
    for record in records:
        signature = (record.get("type"), record.get("method"), record.get("url"))
        if signature[0] == "graph":
            assert signature == ("graph", "GET", graph_url(graph_person)), record
            assert record.get("authorization") == "Bearer synthetic-graph", record
            continue
        assert signature in ALLOWED_RECORDS, record
    graphs = [record for record in records if record.get("type") == "graph"]
    assert len(graphs) == expected_graph, graphs
    calls = [record for record in records if record.get("type") == "server_search"]
    assert len(calls) == expected_search, calls
    for call in calls:
        assert call["method"] == "POST" and call["url"] == URL, call
        entity, = call["body"]["entityRequests"]
        assert entity["entityType"] == "People", entity
        assert entity["query"] == {"queryString": "Ada Example", "displayQueryString": "Ada Example"}, entity
        for field in ("MRI", "DisplayName", "EmailAddresses", "JobTitle", "Department", "CompanyName", "OfficeLocation", "Phones"):
            assert field in entity["fields"], (field, entity["fields"])


def run(case):
    timer = None
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache = root / "server", root / "cache"
        prepare(syn, cache, case)
        outbound = OUT / f"{case}.jsonl"
        outbound.write_text("")
        if case == "retry":
            def fix():
                (syn / "search-People-0.json").write_text(json.dumps(response([correct()])))
            timer = threading.Timer(1.6, fix)
            timer.start()
        if case == "stale":
            def switch():
                deadline = time.time() + 15
                while time.time() < deadline:
                    if outbound.exists() and "\"type\":\"graph\"" in outbound.read_text():
                        break
                    time.sleep(0.02)
                time.sleep(3.3)
                graph_fixture(syn, graph_body(SAM, "Sam Sample", "Sam New"))
            timer = threading.Timer(0.1, switch)
            timer.start()
        if case == "stale":
            os.environ["OPENTEAMS_RUNE_SYNTHETIC_GRAPH_DELAY_MS"] = "3000"
        try:
            tree = harness.run_case(case, actions(case), syn, cache, outbound)
        finally:
            if case == "stale":
                os.environ.pop("OPENTEAMS_RUNE_SYNTHETIC_GRAPH_DELAY_MS", None)
        if timer is not None:
            timer.join(timeout=5)
        records = [json.loads(line) for line in outbound.read_text().splitlines() if line.strip()]
        expected_graph, expected_search = EXPECTED.get(case, (0, 1))
        if case == "stale":
            graphs = [record for record in records if record.get("type") == "graph"]
            assert len(graphs) == 2, graphs
            assert graphs[0]["url"] == graph_url(ADA) and graphs[1]["url"] == graph_url(SAM), graphs
            for record in records:
                if record.get("type") == "graph":
                    assert record.get("authorization") == "Bearer synthetic-graph", record
                else:
                    assert (record.get("type"), record.get("method"), record.get("url")) in ALLOWED_RECORDS, record
            assert [r for r in records if r.get("type") == "server_search"] == []
        else:
            check_request(records, expected_graph, expected_search)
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
        if case == "stale":
            assert by_key.get("teams-profile-card-name") == "Sam Sample", by_key
            assert by_key.get("teams-profile-card-title") == "Sam New", by_key
            assert "Stale Ada" not in text, text
            print(f"PASS {case}: a stale response after switching person does not replace the new card", flush=True)
            return
        if case == "graph-success":
            assert by_key.get("teams-profile-card-name") == "Ada Graph", by_key
            assert by_key.get("teams-profile-card-title") == "Graph Lead", by_key
            assert by_key.get("teams-profile-card-department") == "Platform", by_key
            assert by_key.get("teams-profile-card-company") == "Graph Co", by_key
            assert by_key.get("teams-profile-card-location") == "Remote", by_key
            assert by_key.get("teams-profile-card-email") == "ada.graph@example.test", by_key
            assert by_key.get("teams-profile-card-phones") == "+1 555 0100, +1 555 0101", by_key
            assert by_key.get("teams-profile-card-presence") == "Do not disturb", by_key
            print(f"PASS {case}: Graph user lookup maps identity, mail, role, org and phones", flush=True)
            return
        if case == "restricted":
            assert by_key.get("teams-profile-card-name") == "Ada Restricted", by_key
            assert "teams-profile-card-title" not in keys and "teams-profile-card-email" not in keys, keys
            assert "teams-profile-card-error" not in keys and "teams-profile-card-empty" not in keys, keys
            print(f"PASS {case}: restricted Graph fields leave absent rows empty", flush=True)
            return
        if case == "wrong-id":
            assert by_key.get("teams-profile-card-title") == "Design Lead", by_key
            assert "Wrong Person" not in text, text
            print(f"PASS {case}: a wrong Graph id falls back to the exact-MRI person card", flush=True)
            return
        if case == "fallback":
            assert by_key.get("teams-profile-card-title") == "Design Lead", by_key
            assert "teams-profile-card-error" not in keys, keys
            print(f"PASS {case}: a forbidden Graph lookup falls back to exact-MRI search", flush=True)
            return
        if case == "retry":
            assert by_key.get("teams-profile-card-title") == "Design Lead", by_key
            assert "teams-profile-card-error" not in keys, keys
            print(f"PASS {case}: a failed lookup retries and shows the card", flush=True)
            return
        assert by_key.get("teams-profile-card-name") == "Ada Example", by_key
        assert by_key.get("teams-profile-card-presence") == "Do not disturb", by_key
        assert "teams-status-dialog" not in keys, keys
        card_buttons = []
        for element in tree["elements"]:
            path = str(element.get("path", ""))
            if element.get("role") == "button" and ("/teams-profile-card/" in path or path.endswith("/teams-profile-card")):
                card_buttons.append(element.get("key"))
        assert card_buttons == ["teams-profile-card-close", "teams-profile-watch", "teams-profile-priority", "teams-profile-block"], card_buttons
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
    print(f"ALL PROFILE CARD E2E CHECKS PASSED ({len(CASES)}/{len(CASES)})")
