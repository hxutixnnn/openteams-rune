#!/usr/bin/env python3
import base64
import hashlib
import json
import os
import pathlib
import tempfile

import teams_batch2_fixtures as fx

OUT = pathlib.Path(os.environ.get("IMAGE_ALT_PROOF_OUT", "target/image-alt-proof"))
CHAT = "chat-alt-1"
PNG = pathlib.Path("apps/desktop/assets/teams-inline.png").resolve()
MEDIA = "https://example.asyncgw.teams.microsoft.com"
VIEW = "https://example-api.asm.skype.com"
RECEIVED_URL = "https://statics.teams.cdn.office.net/openteams/inline.png"


def seed(root, html="<p>Ready</p>", with_upload=True):
    syn, cache, outbound = root / "syn", root / "cache", root / "outbound.jsonl"
    chats = [fx.chat(CHAT, "Alt Chat")]
    messages = {CHAT: [fx.message(CHAT, "m1", fx.SAM, "Sam Sample", html)]}
    fx.seed(syn, cache, chats, messages)
    if with_upload:
        (syn / "upload.json").write_text(json.dumps({
            "regionGtms": {"ams": VIEW + "/", "amsV2": MEDIA + "/"},
            "delayMs": 0,
            "objects": [{"id": "alt-image", "status": 201}],
        }))
    return syn, cache, outbound


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as td:
        syn, cache, outbound = seed(pathlib.Path(td))
        outbound.write_text("")
        alt = 'Chart <2> & "notes"'
        escaped = "Chart &lt;2&gt; &amp; &quot;notes&quot;"
        fx.run_case(
            "01-outgoing-alt",
            [
                {"t": 0.7, "type": "click", "key": "composer", "wait_s": 10},
                {"t": 1.2, "type": "drop_files", "drop_files": {"paths": [str(PNG)], "key": "composer", "hover": 0.1, "wait_s": 10}},
                {"t": 2.1, "type": "click", "key": "teams-upload-alt-0", "wait_s": 10},
                {"t": 2.4, "type": "type", "text": alt},
                {"t": 3.4, "type": "tap", "key": "submit", "wait_s": 10},
                {"t": 4.4, "type": "mark", "name": "sent"},
            ],
            syn, cache, outbound, OUT,
        )
        sends = [row for row in fx.records(outbound) if row.get("chat") == CHAT and "clientmessageid" in row]
        assert len(sends) == 1, sends
        content = sends[0]["content"]
        url = VIEW + "/v1/objects/alt-image/views/imgo"
        expected = (
            f'<p><img id="alt-image" itemid="alt-image" href="{url}" target-src="{url}" src="{url}" '
            f'alt="{escaped}" itemtype="http://schema.skype.com/AMSImage"></p>'
        )
        assert content == expected, content
        print("PASS outgoing image alt text is escaped into the AMS image HTML")

        raw = PNG.read_bytes()
        upload_events = [row for row in fx.records(outbound) if row.get("type") == "media_upload"]
        assert upload_events[-1]["sha256"] == hashlib.sha256(raw).hexdigest(), upload_events
        print("PASS the image bytes are still uploaded unchanged")

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        syn, cache, outbound = seed(root, f'<p>Inline picture</p><img src="{RECEIVED_URL}" alt="Quarterly chart">', with_upload=False)
        media = root / "media"
        media.mkdir()
        (media / "inline.png").write_bytes(PNG.read_bytes())
        (media / "media.json").write_text(json.dumps({RECEIVED_URL: "inline.png"}))
        tree = fx.run_case(
            "02-received-alt",
            [{"t": 0.8, "type": "mark", "name": "ready"}],
            syn, cache, outbound, OUT,
            extra_args=("--teams-media-dir", str(media)),
        )
        labels = [e.get("label") for e in tree["elements"]]
        assert "Quarterly chart" in labels, sorted(set(label for label in labels if label))
        print("PASS received image alt text remains the accessible image name")

    print("ALL IMAGE ALT E2E CHECKS PASSED (3/3)")


if __name__ == "__main__":
    main()
