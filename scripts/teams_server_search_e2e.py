import datetime
import hashlib
import json
import os
import pathlib
import sys
import tempfile
import uuid

sys.dont_write_bytecode = True
import teams_search_e2e as inspector
from teams_new_chat_e2e import SAM, seed

OUT = pathlib.Path(os.environ.get("SERVER_SEARCH_PROOF_OUT", "target/server-search-proof"))
URL = "https://substrate.office.com/searchservice/api/v2/query"
CHAT = "19:archive@thread.v2"
TARGET = "1736942400000"
MID = "msg_teams" + hashlib.sha256(f"{CHAT}\n{TARGET}".encode()).hexdigest()[:24]
FILE = "https://example.sharepoint.com/sites/Plans/Orchid.docx"
SOFT = "NOT (isClientSoftDeleted:TRUE)"
PREFIX = "Extension_SkypeSpaces_ConversationPost_Extension_"
FROM = f"({PREFIX}FromSkypeInternalId_String:{SAM}) AND orchid"
FIELDS = [PREFIX + name for name in (
    "FromSkypeInternalId_String", "FileData_String", "ThreadType_String", "SkypeGroupId_String",
    "SenderTenantId_String", "ImageSrc_String", "ParentMessageId_String", "ImageSrc_String", "AmsReferences_StringArray",
)]


def response(kind, sources, more=False):
    rows = [{"Id": f"{kind}-{i}", "Source": src} for i, src in enumerate(sources)]
    return {"EntitySets": [{"EntityType": kind, "ResultSets": [{
        "Results": rows, "Total": 26 if more else len(rows), "MoreResultsAvailable": more,
    }]}]}


def prepare(syn, cache, name):
    seed(syn, cache)
    hit = {"ClientThreadId": CHAT, "InternetMessageId": TARGET, "Preview": "Orchid launch notes",
           "Sender": {"EmailAddress": {"Name": "Sam Sample"}}, "ConversationTopic": "Archived project"}
    people = {"MRI": SAM, "DisplayName": "Sam Sample", "EmailAddresses": ["sam@example.test"]}
    file = {"FileName": "Orchid.docx", "DefaultEncodingUrl": FILE}
    for kind, src in [("Message", hit), ("People", people), ("File", file)]:
        payload = response(kind, [] if name == "empty" else [src], kind == "Message" and name != "empty")
        if name == "error":
            payload = {"error": {"code": "ServiceUnavailable"}}
        (syn / f"search-{kind}-0.json").write_text(json.dumps(payload))
    second = dict(hit, InternetMessageId="1736942500000", Preview="Orchid second page")
    (syn / "search-Message-25.json").write_text(json.dumps(response("Message", [second])))
    (syn / "search-target.json").write_text(json.dumps({
        "id": TARGET, "content": "<p>Full historical Orchid message loaded by ID</p>",
        "from": {"mri": SAM}, "imDisplayName": "Sam Sample", "originalArrivalTime": "2025-01-15T12:00:00Z",
    }))
    latest = [{"id": str(1768478400000 + i * 1000), "chat_id": CHAT, "sender_name": "Sam Sample", "sender_id": SAM,
               "arrival": f"2026-01-15T12:00:{i:02d}Z", "html": f"<p>Recent update {i}</p>", "reactions": [], "links": []}
              for i in range(35)]
    (syn / "messages" / f"{CHAT}.json").write_text(json.dumps(latest))
    assert all(CHAT.encode() not in f.read_bytes() and TARGET.encode() not in f.read_bytes() for f in cache.glob("*.json"))
    assert all(row["id"] != TARGET for row in latest)


def actions(name):
    steps = []
    t = 1.0

    def tap(key, value=None):
        nonlocal t
        steps.append({"t": t, "type": "click" if value else "tap", "key": f"teams-search-{key}", "wait_s": 10})
        if value:
            steps.append({"t": t + 0.22, "type": "type", "text": value})
        t += 1.0

    tap("input", "orchid")
    if name == "filters":
        tap("from")
        tap("sender", "sam")
        tap(f"from-{SAM}")
        tap("attachment")
        tap("mentions")
        tap("week")
        tap("month")
        tap("custom")
        tap("start", "2025-01-01")
        tap("end", "2025-01-31")
    elif name == "page":
        tap("more")
    elif name == "open":
        tap(f"msg-{MID}")
    elif name == "file":
        tap("file-0")
    steps.append({"t": t + 1.1, "type": "mark", "name": name})
    return steps


def check_requests(records, name):
    calls = [r for r in records if r["type"] == "server_search"]
    assert len({r["headers"]["clientRequestId"] for r in calls}) == len(calls)
    messages = []
    for call in calls:
        assert call["method"] == "POST" and call["url"] == URL
        headers, body = call["headers"], call["body"]
        rid = headers["clientRequestId"]
        assert uuid.UUID(rid).version == 4 and rid == headers["client-request-id"] == headers["x-ms-request-id"]
        assert headers["x-anchormailbox"] == headers["X-RoutingParameter-SessionKey"] == "OID:synthetic-account@synthetic-tenant"
        assert headers["Content-Type"] == "application/json" and headers["X-Client-Version"] == "T2.1"
        assert headers["client-session-id"] == headers["x-ms-session-id"] and "Authorization" not in headers
        entity, = body["entityRequests"]
        kind = entity["entityType"]
        tab = {"Message": "Messages", "People": "People", "File": "Files"}[kind]
        assert body["scenario"] == {"Name": "powerbar", "Dimensions": [
            {"DimensionName": "QueryType", "DimensionValue": tab},
            {"DimensionName": "FormFactor", "DimensionValue": "general.web.reactSearch"}]}
        assert entity["size"] == 25
        if kind == "Message":
            messages.append(body)
        elif kind == "People":
            assert entity["contentSources"] == ["Exchange"] and "MRI" in entity["fields"]
        else:
            assert entity["contentSources"] == ["OneDriveBusiness", "SharePoint", "Exchange"]
            assert entity["query"] == {"queryString": "orchid", "displayQueryString": "orchid"}
            assert "DefaultEncodingUrl" in entity["fields"] and body["textDecorations"] == "Off"
    assert sorted(c["body"]["entityRequests"][0]["entityType"] for c in calls[:3]) == ["File", "Message", "People"]
    expected = [f"{SOFT} orchid"]
    if name == "filters":
        assert calls[3]["body"]["entityRequests"][0]["query"] == {"queryString": "sam", "displayQueryString": "sam"}
        suffix = f"hasattachment:yes AND mentions:syntheticaccount AND {SOFT} {FROM}"
        expected.extend([f"{SOFT} {FROM}", f"hasattachment:yes AND {SOFT} {FROM}", suffix])
        today = datetime.datetime.now(datetime.timezone.utc).date()
        month = today.replace(day=1)
        for start, end in [(today - datetime.timedelta(days=7), today),
                           ((month - datetime.timedelta(days=1)).replace(day=1), month), ("2025-01-01", "2025-02-01")]:
            expected.append(f"sent >= {start}T00:00:00.000Z AND sent < {end}T00:00:00.000Z AND {suffix}")
    elif name == "page":
        expected *= 2
        assert len(messages) == 2 and messages[0]["logicalId"] == messages[1]["logicalId"]
        assert messages[0]["cvid"] == messages[1]["cvid"]
    assert len(messages) == len(expected) and len(calls) == len(messages) + 2 + (name == "filters"), calls
    for index, (body, expression) in enumerate(zip(messages, expected)):
        assert body["timezone"] == "UTC"
        assert body["entityRequests"] == [{
            "entityType": "Message", "contentSources": ["Teams"], "topResultsCount": 8,
            "propertySet": "Optimized", "fields": FIELDS, "size": 25, "from": 25 if name == "page" and index else 0,
            "query": {"queryString": expression, "displayQueryString": "orchid"},
        }], (expression, body)


def run(name):
    with tempfile.TemporaryDirectory() as td:
        syn, cache = pathlib.Path(td) / "server", pathlib.Path(td) / "cache"
        prepare(syn, cache, name)
        outbound, external = OUT / f"{name}.jsonl", OUT / f"{name}.external"
        outbound.write_text("")
        external.write_text("")
        os.environ.update(OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND=str(outbound), HARNESS_OPEN_EXTERNAL_LOG=str(external), TZ="UTC")
        tree = inspector.run_case(name, actions(name), syn, cache)
        records = [json.loads(line) for line in outbound.read_text().splitlines()]
        check_requests(records, name)
        keys, text = inspector.keys_of(tree), inspector.all_text(tree)
        assert ("teams-search-empty" in keys) == (name == "empty")
        assert ("teams-search-error" in keys) == (name == "error")
        if name == "empty":
            assert "No results found" in text
        elif name == "error":
            assert "Teams search returned an invalid response." in text
        elif name == "open":
            assert [r for r in records if r["type"] == "search_target"] == [{
                "method": "GET", "type": "search_target",
                "url": f"https://teams.cloud.microsoft/api/csa/synthetic/api/v1/chats/19%3Aarchive%40thread.v2/messages/{TARGET}",
            }]
            path = cache / f"chat-{hashlib.sha256(CHAT.encode()).hexdigest()}.json"
            rows = json.loads(path.read_text())["payload"]
            assert len(rows) == 36 and sum(row["id"] == TARGET for row in rows) == 1
            assert "Full historical Orchid message loaded by ID" in text and "Archived project" in text, text
            tag, = [e for e in tree["elements"] if e.get("key") == f"teams-search-highlight-{MID}"]
            assert 0 < tag["rect"][1] < 880 and tag["rect"][0] < 1100, tag
        else:
            assert f"teams-search-msg-{MID}" in keys and "Orchid launch notes" in text
            assert "People (1)" in text and "Sam Sample" in text and "Files (1)" in text and "Orchid.docx" in text
            assert ("teams-search-more" in keys) == (name != "page")
            if name == "page":
                assert "Messages (2)" in text and "Orchid second page" in text
            if name == "file":
                opened, = [json.loads(line) for line in external.read_text().splitlines()]
                assert (opened["kind"], opened["url"]) == ("openExternal", FILE)
            assert not (cache / f"chat-{hashlib.sha256(CHAT.encode()).hexdigest()}.json").exists()
        print(f"PASS {name}: server search in session scene", flush=True)


if __name__ == "__main__":
    inspector.OUT = OUT
    OUT.mkdir(parents=True, exist_ok=True)
    for case in ("grouped", "filters", "page", "empty", "error", "open", "file"):
        run(case)
