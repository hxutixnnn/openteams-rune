#!/usr/bin/env python3
import os
import pathlib
import sys
import tempfile

sys.dont_write_bytecode = True
import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("LOCALIZATION_PROOF_OUT", "target/localization-proof"))
CHAT = "chat-localization-1"
ARRIVAL = "2025-12-12T00:40:00Z"
AT = "2025-12-12T00:40:00Z"


def fixture(root):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(CHAT, "Localization Chat", unread=2, last="m1")]
    messages = {
        CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", "<p>Hello localized world</p>", arrival=ARRIVAL)],
    }
    fx.seed(syn, cache, chats, messages)
    outbound.write_text("")
    return syn, cache, outbound


def run(name, actions, syn, cache, outbound, language, writes=False):
    args = ["--language", language]
    if writes:
        args.append("--harness-writes")
    return fx.run_case(name, actions, syn, cache, outbound, OUT, extra_args=tuple(args), extra_env={"TZ": "UTC"})


def words(tree):
    values = set()
    for element in tree.get("elements", []):
        for field in ("text", "label", "help", "placeholder", "value"):
            value = element.get(field)
            if isinstance(value, str) and value:
                values.add(value)
    return values


def date_and_time(tree):
    by_key = {element.get("key"): element.get("text") for element in tree.get("elements", []) if element.get("key")}
    date = next((value for key, value in by_key.items() if key.startswith("teams-date-label-")), "")
    return date, by_key.get("teams-time", "")


def open_chat_menu(t):
    return [
        {"t": t, "type": "click", "key": "ib-" + fx.sid(CHAT), "button": "secondary", "wait_s": 10},
        {"t": t + 0.6, "type": "mark", "name": "menu"},
    ]


def open_message_menu(t):
    return [
        {"t": t, "type": "tap", "key": "teams-menu-" + fx.mid(CHAT, "m1"), "wait_s": 10},
        {"t": t + 0.7, "type": "mark", "name": "message-menu"},
    ]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        tree = run("01-english", open_chat_menu(1.4), syn, cache, outbound, "en")
        text = words(tree)
        assert {"New chat", "Teams and channels", "People in this chat", "Mark all as read", "Filter unread chats", "Schedule message"} <= text, sorted(text)
        assert {"Pop out chat", "Hide chat", "Mute"} <= text, sorted(text)
        assert date_and_time(tree) == ("Dec 12, 2025", "12:40 AM"), date_and_time(tree)
        print("PASS English Teams labels and date/time render by default")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        tree = run("02-french", open_chat_menu(1.4), syn, cache, outbound, "fr")
        text = words(tree)
        assert {"Nouvelle conversation", "Équipes et canaux", "Personnes dans cette conversation", "Tout marquer comme lu",
                "Filtrer les conversations non lues", "Planifier le message",
                "Ouvrir la conversation dans une fenêtre", "Masquer la conversation", "Mettre en sourdine"} <= text, sorted(text)
        assert not ({"New chat", "Teams and channels", "People in this chat", "Mark all as read", "Pop out chat", "Hide chat"} & text), sorted(text)
        assert date_and_time(tree) == ("12 déc. 2025", "00:40"), date_and_time(tree)
        print("PASS French Teams labels, chat menu and date/time replace English")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        tree = run("03-german", open_chat_menu(1.4), syn, cache, outbound, "de")
        text = words(tree)
        assert {"Neuer Chat", "Teams und Kanäle", "Personen in diesem Chat", "Alle als gelesen markieren",
                "Ungelesene Chats filtern", "Nachricht planen",
                "Chat in eigenem Fenster öffnen", "Chat ausblenden", "Stummschalten"} <= text, sorted(text)
        assert not ({"New chat", "Teams and channels", "People in this chat", "Mark all as read", "Pop out chat", "Hide chat"} & text), sorted(text)
        assert date_and_time(tree) == ("12. Dez. 2025", "00:40"), date_and_time(tree)
        print("PASS German Teams labels, chat menu and date/time replace English")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        actions = [
            {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
            {"t": 0.9, "type": "type", "text": "/settings"},
            {"t": 1.5, "type": "key", "name": "Enter"},
            {"t": 2.4, "type": "tap", "key": "settings-language-select-trigger", "wait_s": 10},
            {"t": 3.2, "type": "tap", "key": "popup-item-fr", "wait_s": 10},
            {"t": 3.9, "type": "mark", "name": "french"},
            {"t": 4.3, "type": "tap", "key": "settings-back", "wait_s": 10},
        ] + open_chat_menu(5.0)
        tree = run("04-runtime-switch", actions, syn, cache, outbound, "en", writes=True)
        text = words(tree)
        assert {"Nouvelle conversation", "Équipes et canaux", "Personnes dans cette conversation",
                "Ouvrir la conversation dans une fenêtre", "Masquer la conversation"} <= text, sorted(text)
        assert not ({"New chat", "Teams and channels", "People in this chat", "Pop out chat", "Hide chat"} & text), sorted(text)
        assert date_and_time(tree) == ("12 déc. 2025", "00:40"), date_and_time(tree)
        print("PASS switching language in Settings rebuilds the Teams UI in French")

    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))
        actions = [
            {"t": 0.5, "type": "click", "key": "composer", "wait_s": 10},
            {"t": 0.9, "type": "type", "text": "/settings"},
            {"t": 1.5, "type": "key", "name": "Enter"},
            {"t": 2.8, "type": "mark", "name": "settings"},
        ]
        tree = run("05-settings-french", actions, syn, cache, outbound, "fr")
        text = words(tree)
        assert {"Langue", "Modifier la langue d'affichage d'OpenTeams Rune", "Notifications Teams", "Compte Microsoft Teams"} <= text, sorted(text)
        assert not ({"Change the display language for OpenTeams Rune", "Teams notifications", "Microsoft Teams account"} & text), sorted(text)
        print("PASS Teams-mode Settings rows are localized in French")

    for lang, forward_label, chat_label, wrong in (
        ("en", "Forward", "Chat", ()),
        ("fr", "Transférer", "Conversation", ("Suivant",)),
        ("de", "Weiterleiten", "Chat", ("Vorwärts",)),
    ):
        with tempfile.TemporaryDirectory() as td:
            syn, cache, outbound = fixture(pathlib.Path(td))
            tree = run(f"06-{lang}-message-menu", open_message_menu(1.2), syn, cache, outbound, lang)
            text = words(tree)
            assert forward_label in text, sorted(text)
            assert not (set(wrong) & text), sorted(text)
            print(f"PASS {lang} message menu shows {forward_label}")
        with tempfile.TemporaryDirectory() as td:
            syn, cache, outbound = fixture(pathlib.Path(td))
            actions = open_message_menu(1.2) + [
                {"t": 2.4, "type": "tap", "key": "popup-item-forward", "wait_s": 10},
                {"t": 3.6, "type": "mark", "name": "forward-dialog"},
            ]
            tree = run(f"07-{lang}-forward-dialog", actions, syn, cache, outbound, lang)
            keys, text = fx.keys_of(tree), words(tree)
            assert "teams-forward-chat-" + CHAT in keys, sorted(keys)[:40]
            assert chat_label in text, sorted(text)
            print(f"PASS {lang} forward dialog shows singular {chat_label}")

    print("ALL LOCALIZATION E2E CHECKS PASSED (11/11)")


if __name__ == "__main__":
    main()
