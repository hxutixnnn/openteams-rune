import hashlib
import json
import os
import pathlib
import sys
import tempfile

sys.dont_write_bytecode = True
import teams_drafts_e2e as harness

OUT = pathlib.Path(os.environ.get("FORMATTING_PROOF_OUT", "target/formatting-proof"))
A, B = "chat-draft-1", "chat-draft-2"
URL = "https://example.org/guide?a=1&b=2"
LINK = '<p><a href="https://example.org/guide?a=1&amp;b=2">Guide</a></p>'
CODE = '<p itemType="http://schema.skype.com/CodeBlockEditor"><pre class="language-rust skipProofing" spellcheck="false"><code>n &lt; 4</code></pre></p>'
CASES = [
    ("bold", "b", "Heavy", "<p><strong>Heavy</strong></p>"),
    ("italic", "i", "Lean", "<p><i>Lean</i></p>"),
    ("underline", "u", "Line", "<p><u>Line</u></p>"),
    ("strike", "logo+ctrl+x", "Strike", "<p><s>Strike</s></p>"),
    ("inline-code", "shift+c", "fn()", '<p><code class="skipProofing" spellcheck="false">fn()</code></p>'),
    ("bullets", "shift+8", "Bullet", "<ul><li>Bullet</li></ul>"),
    ("numbered", "shift+7", "First", "<ol><li>First</li></ol>"),
    ("quote", "alt+4", "Quote", "<blockquote><p>Quote</p></blockquote>"),
    ("h1", "alt+1", "Large", "<h1>Large</h1>"),
    ("h2", "alt+2", "Medium", "<h2>Medium</h2>"),
    ("h3", "alt+3", "Small", "<h3>Small</h3>"),
    ("paragraph", "alt+p", "Normal", "<p><strong>Normal</strong></p>"),
    ("link", "k", "Guide", LINK),
    ("code-block", "shift+b", "n < 4", CODE),
]


def digest(value):
    return hashlib.sha256(value.encode()).hexdigest()


class Steps:
    def __init__(self):
        self.actions = []
        self.t = 1.0

    def add(self, kind, delay=0.28, **args):
        self.actions.append({"type": kind, "t": round(self.t, 3), **args})
        self.t += delay

    def tap(self, key, delay=0.35):
        self.add("tap", delay, key=key, wait_s=8)

    def click(self, key="composer"):
        self.add("click", key=key, wait_s=8)

    def type(self, value):
        self.add("type", 0.22 + len(value) * 0.014, text=value, every=0.014)

    def key(self, chord):
        *mods, key = chord.split("+")
        self.add("key", name=key, cmd=True, **{mod: True for mod in mods})

    def select_chat(self, chat):
        self.tap("ib-ses_teams" + digest(chat)[:24], 0.62)

    def send(self):
        self.tap("submit", 0.84)


def run(name, steps, original=None, sender_name=None):
    with tempfile.TemporaryDirectory() as tmp:
        syn, cache = pathlib.Path(tmp) / "server", pathlib.Path(tmp) / "cache"
        cache.mkdir()
        harness.seed(syn, cache)
        if original:
            server = syn / "messages" / f"{A}.json"
            message, = json.loads(server.read_text())
            message.update(sender_id="8:orgid:synthetic-account", sender_name=sender_name or "Synthetic User", html=original)
            server.write_text(json.dumps([message]))
            local = cache / f"chat-{digest(A)}.json"
            local.write_text(json.dumps({**json.loads(local.read_text()), "payload": [message]}))
        path = OUT / f"{name}.jsonl"
        path.write_text("")
        steps.t += 0.55
        steps.add("mark", name=name)
        tree = harness.run_case(name, steps.actions, syn, cache, path)
        events = [json.loads(line) for line in path.read_text().splitlines()]
        writes = [e for e in events if e.get("type") not in ("chat_settings", "reaction_window")]
        return writes, tree


def formats(mode, cases):
    steps = Steps()
    steps.click()
    if mode == "buttons":
        steps.tap("teams-format")
    for control, chord, value, _ in cases:
        if control == "paragraph":
            steps.key("alt+1")
        if mode == "buttons":
            steps.tap("format-" + control)
        else:
            steps.key(chord)
        if control == "paragraph":
            steps.key("b")
        if control == "link":
            steps.click("format-link-label")
            steps.type(value)
            steps.click("format-value")
            steps.type(URL)
            steps.tap("format-apply")
        else:
            if control == "code-block":
                steps.click("format-value")
                steps.type("Rust")
                steps.tap("format-apply")
            steps.type(value)
        steps.send()
    name = f"{mode}-{cases[0][0]}"
    writes, tree = run(name, steps)
    expected = [(A, value, "RichText/Html", content) for _, _, value, content in cases]
    got = [(e.get("chat"), e.get("text"), e.get("messageType"), e.get("content")) for e in writes]
    assert got == expected, (name, got, expected)
    assert len({e["clientmessageid"] for e in writes}) == len(cases)
    rich = [e for e in tree["elements"] if (e.get("key") or "").startswith("teams-rich-body-")]
    for _, _, value, _ in cases:
        assert any(value in (e.get("text") or "") for e in rich), (name, value, [e.get("text") for e in rich])
    if cases[-1][0] == "code-block":
        assert "rust" in harness.all_text(tree)
    print(f"PASS {name}: exact HTML and rendered " + ", ".join(c[0] for c in cases), flush=True)


def draft():
    steps = Steps()
    steps.click()
    steps.key("shift+x")
    steps.type("Keep me")
    steps.key("a")
    steps.tap("format-underline")
    steps.select_chat(B)
    steps.click()
    steps.type("Other")
    steps.send()
    steps.select_chat(A)
    steps.send()
    writes, tree = run("draft", steps)
    assert [(e["chat"], e["content"]) for e in writes] == [(B, "Other"), (A, "<p><u>Keep me</u></p>")], writes
    assert "Keep me" in harness.all_text(tree)
    assert not any(k.startswith("teams-draft-badge-") for k in harness.keys_of(tree))
    print("PASS selection, expanded compose shortcut and draft isolation", flush=True)


def expanded_steps():
    steps = Steps()
    steps.click()
    steps.key("shift+x")
    steps.type("First")
    steps.add("key", name="Enter")
    steps.type("Second")
    return steps


def expanded():
    writes, tree = run("expanded-height", expanded_steps())
    assert not writes, writes
    composer = next(element for element in tree["elements"] if element.get("key") == "composer")
    assert composer["rect"][3] >= 300, composer
    prompt = next(element for element in tree["elements"] if element.get("key") == "prompt")
    assert "First\nSecond" in (prompt.get("text") or ""), prompt
    steps = expanded_steps()
    steps.send()
    writes, tree = run("expanded-send", steps)
    assert len(writes) == 1, writes
    assert writes[0]["text"] == "First\nSecond", writes[0]
    print("PASS expanded compose holds height and sends a multiline draft", flush=True)


def paragraph():
    steps = Steps()
    steps.click()
    steps.key("alt+2")
    steps.type("Plain again")
    steps.key("alt+p")
    steps.send()
    writes, tree = run("paragraph", steps)
    assert [(e["messageType"], e["content"]) for e in writes] == [("RichText/Html", "<p>Plain again</p>")], writes
    assert "Plain again" in harness.all_text(tree)
    print("PASS heading restored to plain paragraph", flush=True)


def editing():
    steps = Steps()
    mid = "msg_teams" + digest(A + "\nm1")[:24]
    steps.tap("teams-menu-" + mid)
    steps.tap("popup-item-edit")
    steps.type(" revised")
    steps.send()
    original = "<h2>Project</h2><p><strong>One</strong> <i>two</i> <u>three</u> <s>four</s></p>" + LINK + CODE + "<p>Notes</p>"
    writes, tree = run("edit", steps, original)
    event, = writes
    assert (event["chat"], event["type"], event["messageId"], event["messageType"]) == (A, "edit", "m1", "RichText/Html")
    assert event["content"] == original.replace("Notes", "Notes revised"), event
    assert {"teams-rich-body-" + mid, "teams-edited-" + mid} <= harness.keys_of(tree)
    assert "Notes revised" in harness.all_text(tree)
    print("PASS formatted edit retains headings, styles, link and code language", flush=True)


def edit_switch():
    steps = Steps()
    steps.click()
    steps.add("key", name="Up")
    steps.type(" personal")
    steps.select_chat(B)
    steps.click()
    steps.type("Public")
    steps.send()
    writes, tree = run("edit-switch", steps, "<p><strong>Private</strong></p>")
    assert [(e["chat"], e["content"]) for e in writes] == [(B, "Public")], writes
    assert "teams-edit-banner" not in harness.keys_of(tree) and "personal" not in harness.all_text(tree)
    print("PASS changing chat cannot forward the edit buffer", flush=True)


def invalid_link():
    steps = Steps()
    steps.click()
    steps.key("k")
    steps.click("format-link-label")
    steps.type("Not a link")
    steps.click("format-value")
    steps.type("file:///tmp/example")
    steps.tap("format-apply")
    writes, tree = run("blocked-link", steps)
    assert not writes and "Enter link text" in harness.all_text(tree)
    print("PASS non-web link rejected", flush=True)


def fallback_code_languages():
    code = "let n = 4;"
    original = (
        "<p>Fallback</p><img>"
        '<pre class="language-python"></pre>'
        f'<PRE class="language-rust skipProofing" spellcheck="false"><code>{code}</code></PRE>'
        f"<pre><code>{code}</code></pre>"
        f'<pre class="language-not-a-language"><code>{code}</code></pre>'
        f'<pre class="language-"><code>{code}</code></pre>'
    )
    mid = "msg_teams" + digest(A + "\nm1")[:24]
    steps = Steps()
    steps.tap("teams-menu-" + mid)
    steps.tap("popup-item-forward")
    writes, tree = run("fallback-code-languages", steps, original, sender_name="Sam Sample")
    assert not writes, writes
    elements = tree["elements"]
    frames = [e for e in elements if e.get("role") == "code"]
    assert len(frames) == 4, [e.get("path") for e in frames]
    colors = []
    for frame in frames:
        prefix = frame["path"] + "/"
        rendered = next((e for e in elements if e.get("path", "").startswith(prefix) and e.get("text") == code), None)
        assert rendered is not None, frame["path"]
        colors.append(rendered.get("color"))
    forward = next(e for e in elements if e.get("key") == "teams-forward-original")
    prefix = forward["path"] + "/"
    snippet = next(e["text"] for e in elements if e.get("path", "").startswith(prefix) and "Fallback" in (e.get("text") or ""))
    expected = "Fallback ```rust let n = 4; ``` ``` let n = 4; ``` ``` let n = 4; ``` ``` let n = 4; ```"
    assert snippet == expected, snippet
    assert colors[0] != colors[1], colors
    assert all(color == colors[1] for color in colors[1:]), colors
    print("PASS markdown fallback keeps exact recognized fence text and leaves empty, untagged and unknown fences bare", flush=True)


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    harness.OUT = OUT
    for mode in ("buttons", "shortcuts"):
        for group in [CASES[:5], CASES[5:8], CASES[8:12], CASES[12:]]:
            formats(mode, group)
    draft()
    expanded()
    paragraph()
    editing()
    edit_switch()
    invalid_link()
    fallback_code_languages()
