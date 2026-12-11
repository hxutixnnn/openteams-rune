#!/bin/bash
set -euo pipefail

SKILL_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$SKILL_DIR/../../.." && pwd)"
BIN="${OPENTEAMS_RUNE_BIN:-$REPO_ROOT/target/debug/opencode-desktop}"
FIXTURE="$REPO_ROOT/apps/desktop/assets/fixture.json"
EVIDENCE_ROOT="$REPO_ROOT/target/verify-artifacts"
SCRATCH_PREFIX="ot-verify-"
CURRENT_SCRATCH=""

remove_current_scratch() {
  if [ -n "$CURRENT_SCRATCH" ] && [ -d "$CURRENT_SCRATCH" ]; then
    rm -rf "$CURRENT_SCRATCH"
  fi
  CURRENT_SCRATCH=""
}

trap remove_current_scratch EXIT

usage() {
  echo "usage: verify.sh doctor|reading|scenes|cleanup" >&2
  exit 2
}

ensure_binary() {
  if [ ! -x "$BIN" ]; then
    (cd "$REPO_ROOT" && cargo build --jobs 4 -p opencode-desktop)
  fi
}

seed_cache() {
  local cache_dir="$1"
  mkdir -p "$cache_dir"
  python3 - "$cache_dir" <<'PY'
import hashlib
import json
import pathlib
import sys

root = pathlib.Path(sys.argv[1])

def envelope(payload):
    return {"version": 1, "accountID": "", "tenantID": "", "payload": payload}

def chat(**kw):
    base = {
        "id": "", "title": "", "preview": "", "unread": False,
        "unread_count": 0, "ts": "", "folder_id": None, "members": [],
        "muted": False, "thread_type": "chat", "team_name": "",
        "last_id": "", "last_sender": "",
    }
    base.update(kw)
    return base

def message(**kw):
    base = {
        "id": "", "chat_id": "", "sender_name": "", "sender_id": "",
        "html": "", "arrival": "", "client_message_id": None,
        "reactions": [], "links": [], "mentions_me": False,
        "mentions": [], "reply_to": None, "attachments": [],
        "pinned": False, "compose_time": "", "properties": None,
    }
    base.update(kw)
    return base

chats = [
    chat(
        id="chat-verify-1",
        title="Verify Team Chat",
        preview="Quarterly plan is ready",
        unread=True,
        unread_count=2,
        ts="2026-12-10T09:01:00Z",
        members=[
            {"id": "fixture-oid", "name": "Alex Example"},
            {"id": "sam-1", "name": "Sam Sample"},
            {"id": "priya-1", "name": "Priya Nair"},
        ],
    ),
    chat(
        id="chat-verify-2",
        title="Quarterly plan",
        preview="Draft budget attached",
        ts="2026-12-10T08:00:00Z",
        members=[{"id": "sam-1", "name": "Sam Sample"}],
    ),
]
messages = [
    message(
        id="m1", chat_id="chat-verify-1",
        sender_name="Sam Sample", sender_id="sam-1",
        html='<p><strong>Quarterly plan is ready</strong> — see <a href="https://example.com/plan">the planning doc</a></p><ul><li>milestones for March</li></ul>',
        arrival="2026-12-10T09:00:00Z",
        reactions=[{"key": "like", "count": 2}, {"key": "heart", "count": 1}],
    ),
    message(
        id="m2", chat_id="chat-verify-1",
        sender_name="Sam Sample", sender_id="sam-1",
        html='<p>The budget section is on page 3. @Alex Example please review.</p><p><img itemtype="http://schema.skype.com/Emoji" itemid="smile" alt="🙂"></p>',
        arrival="2026-12-10T09:02:00Z",
        mentions=[{"name": "Alex Example", "mri": "8:orgid:fixture-oid"}],
        mentions_me=True,
        attachments=[{"name": "Quarterly plan.pdf", "url": "https://example.com/Quarterly%20plan.pdf", "kind": "pdf", "size": "2.4 MB"}],
    ),
    message(
        id="m3", chat_id="chat-verify-1",
        sender_name="Alex Example", sender_id="fixture-oid",
        html='<blockquote itemscope="" itemtype="http://schema.skype.com/Reply" itemid="m2"><strong itemprop="mri" itemid="sam-1">Sam Sample</strong><p itemprop="preview">The budget section is on page 3.</p></blockquote><p>Draft budget looks good</p>',
        arrival="2026-12-10T09:03:00Z",
        reply_to={"message_id": "m2", "sender_id": "sam-1", "time_ms": 1765272120000},
    ),
    message(
        id="m4", chat_id="chat-verify-1",
        sender_name="Priya Nair", sender_id="priya-1",
        html='<p><span itemtype="http://schema.skype.com/Mention" itemid="8:orgid:fixture-oid"><span>@Alex Example</span></span> sanity check please</p><pre>budget_total = 42</pre><p><img src="https://statics.teams.cdn.office.net/evergreen-assets/personal-expressions/v2/assets/emoticons/heart/default/40_f.png"></p>',
        arrival="2026-12-10T09:05:00Z",
        reactions=[{"key": "laugh", "count": 1}],
    ),
]
(root / "chats.json").write_text(json.dumps(envelope(chats)))
(root / "folders.json").write_text(json.dumps(envelope([])))
digest = hashlib.sha256(b"chat-verify-1").hexdigest()
(root / f"chat-{digest}.json").write_text(json.dumps(envelope(messages)))
PY
}

assert_tree_contains() {
  local tree_file="$1"
  shift
  local needle
  for needle in "$@"; do
    if ! grep -qF "$needle" "$tree_file"; then
      echo "missing in tree: $needle" >&2
      return 1
    fi
  done
}

assert_tree_not_contains() {
  local tree_file="$1"
  shift
  local needle
  for needle in "$@"; do
    if grep -qF "$needle" "$tree_file"; then
      echo "unexpected in tree: $needle" >&2
      return 1
    fi
  done
}

assert_png_not_blank() {
  local png_file="$1"
  if [ ! -s "$png_file" ]; then
    echo "empty png: $png_file" >&2
    return 1
  fi
  local size
  size="$(stat -f %z "$png_file" 2>/dev/null || stat -c %s "$png_file")"
  if [ "$size" -lt 8000 ]; then
    echo "png too small to be a rendered scene: $png_file ($size bytes)" >&2
    return 1
  fi
  python3 - "$png_file" <<'PY'
import sys
try:
    from PIL import Image
except ImportError:
    print("PIL unavailable, byte-size check only")
    raise SystemExit(0)
img = Image.open(sys.argv[1]).convert("RGB").resize((32, 32))
pixels = list(img.get_flattened_data()) if hasattr(img, "get_flattened_data") else list(img.getdata())
flat = [c for p in pixels for c in p]
mean = sum(flat) / len(flat)
variance = sum((c - mean) ** 2 for c in flat) / len(flat)
print(f"png mean={mean:.1f} variance={variance:.1f}")
if variance < 1:
    print("blank png", file=sys.stderr)
    raise SystemExit(1)
PY
}

new_scratch() {
  mktemp -d "${TMPDIR:-/tmp}/${SCRATCH_PREFIX}XXXXXX"
}

render_fixture_scene() {
  local name="$1"
  local scene="$2"
  local out_dir="$3"
  shift 3
  mkdir -p "$out_dir"
  "$BIN" --scene "$scene" --teams --fixture "$FIXTURE" "$@" \
    --snap "$out_dir/$name.png" \
    --settle --scale 1 --size 1440x900 \
    --tree "$out_dir/$name.tree.json" >/dev/null
}

doctor() {
  ensure_binary
  local scenes
  scenes="$("$BIN" --list-scenes)"
  local expected scene found
  for expected in session home teams-palette; do
    found=0
    for scene in $scenes; do
      if [ "$scene" = "$expected" ]; then
        found=1
      fi
    done
    if [ "$found" -ne 1 ]; then
      echo "missing scene: $expected" >&2
      return 1
    fi
  done
  local out_dir="$EVIDENCE_ROOT/doctor"
  render_fixture_scene main session "$out_dir"
  assert_png_not_blank "$out_dir/main.png"
  assert_tree_contains "$out_dir/main.tree.json" \
    "Verify Team Chat" "Sam Sample" "Quarterly plan is ready" "Message"
  assert_tree_not_contains "$out_dir/main.tree.json" "Claude Opus" "anthropic"
  render_fixture_scene signin teams-signin "$out_dir"
  assert_png_not_blank "$out_dir/signin.png"
  assert_tree_contains "$out_dir/signin.tree.json" "Sign in to Microsoft Teams"
  echo "doctor ok"
  echo "evidence: $out_dir/main.png"
  echo "evidence: $out_dir/main.tree.json"
}

reading() {
  ensure_binary
  local scratch
  scratch="$(new_scratch)"
  CURRENT_SCRATCH="$scratch"
  seed_cache "$scratch/cache"
  local out_dir="$EVIDENCE_ROOT/reading"
  mkdir -p "$out_dir"
  OPENTEAMS_RUNE_CACHE_DIR="$scratch/cache" "$BIN" \
    --scene session --teams --teams-inspector \
    --snap "$out_dir/cache-main.png" \
    --settle --scale 1 --size 1440x900 \
    --tree "$out_dir/cache-main.tree.json" >/dev/null
  assert_png_not_blank "$out_dir/cache-main.png"
  assert_tree_contains "$out_dir/cache-main.tree.json" \
    "Verify Team Chat" "Quarterly plan is ready" "Draft budget looks good" \
    "Sam Sample" "People in this chat" "page 3" "Quarterly plan.pdf" \
    "sanity check please" "budget_total" "@Alex Example"
  assert_tree_not_contains "$out_dir/cache-main.tree.json" "Claude Opus" "anthropic"
  remove_current_scratch
  echo "reading ok"
  echo "evidence: $out_dir/cache-main.png"
  echo "evidence: $out_dir/cache-main.tree.json"
}

scenes() {
  ensure_binary
  local out_dir="$EVIDENCE_ROOT/scenes"
  render_fixture_scene main session "$out_dir"
  render_fixture_scene sidebar home "$out_dir"
  render_fixture_scene inspector session "$out_dir" --teams-inspector
  render_fixture_scene palette teams-palette "$out_dir"
  local name
  for name in main sidebar inspector palette; do
    assert_png_not_blank "$out_dir/$name.png"
    echo "scene ok: $name"
  done
  python3 - "$out_dir" <<'PY'
import hashlib
import pathlib
import sys

root = pathlib.Path(sys.argv[1])
names = ["main", "sidebar", "inspector", "palette"]
digests = {}
for name in names:
    digests[name] = hashlib.md5((root / f"{name}.png").read_bytes()).hexdigest()
    print(f"md5 {name}: {digests[name]}")
if len(set(digests.values())) != 4:
    print("ours scenes are not 4 distinct images", file=sys.stderr)
    raise SystemExit(1)
PY
  assert_tree_contains "$out_dir/main.tree.json" \
    "Verify Team Chat" "Sam Sample" "Quarterly plan is ready" "Quarterly plan.pdf"
  assert_tree_contains "$out_dir/sidebar.tree.json" \
    "Search chats" "New chat" "Verify Team Chat"
  assert_tree_contains "$out_dir/inspector.tree.json" \
    "People in this chat" "Sam Sample" "Shared"
  assert_tree_contains "$out_dir/palette.tree.json" \
    "Search chats, people, and commands" "Recent chats" "New chat"
  assert_tree_not_contains "$out_dir/main.tree.json" "Claude Opus" "anthropic"
  assert_tree_not_contains "$out_dir/palette.tree.json" "Claude Opus" "Toggle terminal" "Toggle review"
  echo "scenes ok"
  echo "evidence: $out_dir"
}

cleanup() {
  find "${TMPDIR:-/tmp}" -maxdepth 1 -name "${SCRATCH_PREFIX}*" -type d -exec rm -rf {} + 2>/dev/null || true
  echo "cleanup ok"
  echo "evidence kept: $EVIDENCE_ROOT"
}

case "${1:-}" in
  doctor) doctor ;;
  reading) reading ;;
  scenes) scenes ;;
  cleanup) cleanup ;;
  *) usage ;;
esac
