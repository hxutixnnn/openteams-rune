import hashlib
import json
import os
import pathlib
import re
import sys
import tempfile
from urllib.parse import quote

sys.dont_write_bytecode = True
import teams_reply_e2e as harness
from teams_new_chat_e2e import save, seed
from teams_search_e2e import all_text, keys_of

OUT = pathlib.Path(os.environ.get("TRANSLATE_PROOF_OUT", "target/translate-proof"))
CHAT = "19:previous@thread.v2"
ID = "1796893200000"
VERSION = "102"
ORIGINAL = "Confirm the release date."
TRANSLATED = "Confirmez la date de sortie."
URL = "https://teams.cloud.microsoft/api/csa/synthetic/api/v1/chats/" + quote(CHAT, safe="") + "/messages/languages/"
HEADERS = {"Accept": "application/json", "Content-Type": "application/json",
           "x-ms-use-acs-translation": "true", "x-ms-knownLanguages": "xx"}
REQUEST_ID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}")


def digest(value):
    return hashlib.sha256(value.encode()).hexdigest()


def key(chat):
    return "msg_teams" + digest(f"{chat}\n{ID}")[:24]


def result(**overrides):
    item = {"id": ID, "version": VERSION, "resultCode": "Success",
            "translatedContent": f"<p>{TRANSLATED}</p>", "translatedSubject": "",
            "translatedTitle": "", "detectedLanguage": {"languageId": "en", "score": 0.98}}
    item.update(overrides)
    return item


def prepare(syn, cache, case):
    seed(syn, cache)
    file = syn / "messages" / f"{CHAT}.json"
    msg, = json.loads(file.read_text())
    mine = case == "own"
    msg.update(id=ID, sender_name="Synthetic User" if mine else "Sam Sample",
               sender_id="synthetic-account" if mine else "sam-1",
               html=f"<p>{ORIGINAL}</p>", message_type="RichText/Html", version=VERSION)
    file.write_text(json.dumps([msg]))
    save(cache, f"chat-{digest(CHAT)}.json", [msg])
    answer = {"status": 200, "body": [result()]}
    if case == "error":
        answer = {"status": 500, "body": {}}
    elif case == "rejected":
        answer = {"status": 200, "body": [result(resultCode="TranslationFailed", translatedContent="")]}
    elif case == "stale":
        answer = {"status": 200, "body": [result(version="205")]}
    elif case == "empty-version":
        answer = {"status": 200, "body": [result(version="")]}
    elif case == "empty":
        answer = {"status": 200, "body": [result(translatedContent="")]}
    elif case == "missing":
        answer = {"status": 200, "body": [result(id="1796999999999")]}
    (syn / "translate.json").write_text(json.dumps(answer))


def actions(case):
    menu = "teams-menu-" + key(CHAT)
    steps = {
        "menu": [menu],
        "own": [menu],
        "translate": [menu, "popup-item-translate"],
        "original": [menu, "popup-item-translate", menu, "popup-item-original"],
    }.get(case, [menu, "popup-item-translate"])
    events = [{"t": 1.0 + i * 0.8, "type": "tap", "key": step, "wait_s": 10} for i, step in enumerate(steps)]
    return events + [{"t": events[-1]["t"] + 1.2, "type": "mark", "name": case}]


def check_requests(case, records, lang):
    calls = [e for e in records if e.get("type") not in ("chat_settings", "reaction_window")]
    if case in ("menu", "own"):
        assert not calls, calls
        return
    assert len(calls) == 1, calls
    event = calls[0]
    assert event["type"] == "translate" and event["method"] == "POST", event
    assert event["url"] == URL + lang, event
    request_id = event["headers"].get("x-ms-request-id", "")
    assert REQUEST_ID.fullmatch(request_id), event
    assert event["headers"] == {**HEADERS, "x-ms-request-id": request_id}, event
    assert event["body"] == [{"id": ID}], event


def run(case):
    with tempfile.TemporaryDirectory() as td:
        syn, cache = pathlib.Path(td) / "server", pathlib.Path(td) / "cache"
        cache.mkdir(parents=True, exist_ok=True)
        prepare(syn, cache, case)
        outbound = OUT / f"{case}.jsonl"
        outbound.write_text("")
        tree = harness.run_case(case, actions(case), syn, cache, outbound)
        records = [json.loads(line) for line in outbound.read_text().splitlines()]
        languages = {e["url"].rsplit("/", 1)[-1] for e in records if e.get("type") == "translate"}
        assert len(languages) <= 1, records
        lang = languages.pop() if languages else "en"
        assert re.fullmatch(r"[a-z]{2,8}", lang), records
        check_requests(case, records, lang)
        keys, text = keys_of(tree), all_text(tree)
        badge = "teams-translated-" + key(CHAT)
        if case == "menu":
            assert "Translate" in text and "Show original" not in text, text
        elif case == "own":
            assert "Translate" not in text and "Show original" not in text, text
        elif case == "translate":
            assert TRANSLATED in text and ORIGINAL not in text, text
            assert badge in keys, keys
            assert "Message translated" in text
        elif case == "original":
            assert ORIGINAL in text and TRANSLATED not in text, text
            assert badge not in keys, keys
        elif case in ("error", "rejected", "empty", "missing"):
            assert ORIGINAL in text and TRANSLATED not in text, text
            assert badge not in keys, keys
            assert "Could not translate this message." in text, text
        elif case in ("stale", "empty-version"):
            assert ORIGINAL in text and TRANSLATED not in text, text
            assert badge not in keys, keys
            assert "The message changed before Teams translated it." in text, text
        print(f"PASS {case}: translate message", flush=True)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    harness.OUT = OUT
    for case in ("menu", "own", "translate", "original", "error", "rejected", "stale", "empty-version", "empty", "missing"):
        run(case)
