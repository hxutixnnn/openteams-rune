#!/usr/bin/env python3
import base64
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("FILE_PREVIEW_PROOF_OUT", "target/file-preview-proof"))
CHAT = "chat-preview-1"
TXT_URL = "https://example-my.sharepoint.com/personal/synthetic/Documents/notes.txt"
PNG_URL = "https://example-my.sharepoint.com/personal/synthetic/Documents/chart.png"
ZIP_URL = "https://example-my.sharepoint.com/personal/synthetic/Documents/archive.zip"
BIG_URL = "https://example-my.sharepoint.com/personal/synthetic/Documents/huge.txt"
DENIED_URL = "https://example-my.sharepoint.com/personal/synthetic/Documents/denied.txt"
PNG = pathlib.Path("apps/desktop/assets/teams-inline.png").resolve()


def attachment(name, url, kind="", size=""):
    return {"name": name, "url": url, "kind": kind, "size": size}


def fixture(root):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(CHAT, "Preview Chat")]
    msg = fx.message(
        CHAT, "m1", fx.SAM, "Sam Sample", "<p>Shared files</p>",
        attachments=[
            attachment("notes.txt", TXT_URL, "txt", "13 B"),
            attachment("chart.png", PNG_URL, "png", "120 B"),
            attachment("archive.zip", ZIP_URL, "zip", "200 B"),
            attachment("huge.txt", BIG_URL, "txt", "5 MB"),
            attachment("denied.txt", DENIED_URL, "txt", "8 B"),
        ],
    )
    fx.seed(syn, cache, chats, {CHAT: [msg]})
    (syn / "preview.json").write_text(json.dumps({"files": {
        TXT_URL: {"status": 200, "base64": base64.b64encode(b"Project notes\n").decode()},
        PNG_URL: {"status": 200, "base64": base64.b64encode(PNG.read_bytes()).decode()},
        BIG_URL: {"status": 200, "base64": base64.b64encode(b"a" * (5 * 1024 * 1024 + 1)).decode()},
        DENIED_URL: {"status": 403, "base64": base64.b64encode(b"Denied").decode()},
    }}))
    return syn, cache, outbound


def card(index):
    return f"teams-attachment-{fx.mid(CHAT, 'm1')}-{index}"


def preview_calls(outbound):
    return [row for row in fx.records(outbound) if row.get("type") == "file_preview"]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = fixture(pathlib.Path(td))

        outbound.write_text("")
        tree = fx.run_case(
            "01-text-preview",
            [{"t": 1.0, "type": "tap", "key": card(0), "wait_s": 10}, {"t": 2.2, "type": "mark", "name": "text"}],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-file-preview" in keys and "teams-file-preview-text" in keys, keys
        assert "Project notes" in text, text
        calls = preview_calls(outbound)
        assert calls == [{"type": "file_preview", "method": "GET", "url": TXT_URL, "authorization": "Bearer synthetic-graph"}], calls
        print("PASS a text file card opens an in-app preview fetched with the authenticated request")

        outbound.write_text("")
        tree = fx.run_case(
            "02-image-preview",
            [{"t": 1.0, "type": "tap", "key": card(1), "wait_s": 10}, {"t": 2.2, "type": "mark", "name": "image"}],
            syn, cache, outbound, OUT,
        )
        keys = fx.keys_of(tree)
        assert "teams-file-preview" in keys and "teams-file-preview-image" in keys, keys
        assert preview_calls(outbound)[-1]["url"] == PNG_URL, preview_calls(outbound)
        print("PASS an image file card opens an in-app image preview")

        outbound.write_text("")
        tree = fx.run_case(
            "03-oversized",
            [{"t": 1.0, "type": "tap", "key": card(3), "wait_s": 10}, {"t": 2.4, "type": "mark", "name": "big"}],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-file-preview-error" in keys and "too large to preview" in text, (keys, text)
        print("PASS a file over the preview size cap reports the size error")

        outbound.write_text("")
        tree = fx.run_case(
            "04-denied",
            [{"t": 1.0, "type": "tap", "key": card(4), "wait_s": 10}, {"t": 2.2, "type": "mark", "name": "denied"}],
            syn, cache, outbound, OUT,
        )
        keys, text = fx.keys_of(tree), fx.all_text(tree)
        assert "teams-file-preview-error" in keys and "HTTP 403" in text, (keys, text)
        print("PASS a rejected download shows the preview error state")

        outbound.write_text("")
        tree = fx.run_case(
            "05-unsupported-type",
            [{"t": 1.0, "type": "tap", "key": card(2), "wait_s": 10}, {"t": 2.2, "type": "mark", "name": "zip"}],
            syn, cache, outbound, OUT,
        )
        keys = fx.keys_of(tree)
        assert "teams-file-preview" not in keys, keys
        assert "teams-inspector" in keys, sorted(k for k in keys if "inspector" in k)
        assert preview_calls(outbound) == [], preview_calls(outbound)
        print("PASS an unsupported type keeps the existing external-file path")

    print("ALL FILE PREVIEW E2E CHECKS PASSED (5/5)")


if __name__ == "__main__":
    main()
