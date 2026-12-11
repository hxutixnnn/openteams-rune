#!/bin/bash
set -euo pipefail

SKILL_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$SKILL_DIR/../../.." && pwd)"
BIN="${OPENTEAMS_RUNE_BIN:-$REPO_ROOT/target/release/openteams-rune}"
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
    case "$BIN" in
      */target/debug/*) (cd "$REPO_ROOT" && cargo build --jobs 4) ;;
      *) (cd "$REPO_ROOT" && cargo build --release --jobs 4) ;;
    esac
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
        ts="2026-12-10T09:00:00Z",
        members=[
            {"id": "fixture-oid", "name": "Alex Example"},
            {"id": "sam-1", "name": "Sam Sample"},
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
        html="<p>Quarterly plan is ready</p>",
        arrival="2026-12-10T09:00:00Z",
        reactions=[{"key": "like", "count": 1}],
    ),
    message(
        id="m2", chat_id="chat-verify-1",
        sender_name="Alex Example", sender_id="fixture-oid",
        html="<p>Draft budget looks good</p>",
        arrival="2026-12-10T09:01:00Z",
    ),
]
prefs = {
    "sidebar_width": 240, "sidebar_open": True,
    "inspector_width": 320, "inspector_open": True,
    "pinned_chats": [], "collapsed_sections": [], "chat_order": [],
    "notifications_enabled": False,
}
(root / "chats.json").write_text(json.dumps(envelope(chats)))
(root / "folders.json").write_text(json.dumps(envelope([])))
digest = hashlib.sha256(b"chat-verify-1").hexdigest()
(root / f"chat-{digest}.json").write_text(json.dumps(envelope(messages)))
(root / "prefs.json").write_text(json.dumps(envelope(prefs)))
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
mean = tuple(sum(p[i] for p in pixels) / len(pixels) for i in range(3))
variance = sum(sum((p[i] - mean[i]) ** 2 for i in range(3)) for p in pixels) / len(pixels)
print(f"png mean={tuple(round(m, 1) for m in mean)} variance={variance:.1f}")
if variance < 1:
    print("blank png", file=sys.stderr)
    raise SystemExit(1)
PY
}

new_scratch() {
  mktemp -d "${TMPDIR:-/tmp}/${SCRATCH_PREFIX}XXXXXX"
}

render_scene() {
  local cache_dir="$1"
  local scene="$2"
  local out_dir="$3"
  mkdir -p "$out_dir"
  OPENTEAMS_RUNE_CACHE_DIR="$cache_dir" "$BIN" \
    --scene "$scene" \
    --snap "$out_dir/$scene.png" \
    --settle --scale 1 \
    --tree "$out_dir/$scene.tree.json" >/dev/null
}

doctor() {
  ensure_binary
  local scenes
  scenes="$("$BIN" --list-scenes)"
  local expected scene found
  for expected in signed-out populated collapsed no-panel settings signin signin-timeout signin-done; do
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
  local scratch
  scratch="$(new_scratch)"
  CURRENT_SCRATCH="$scratch"
  seed_cache "$scratch/cache"
  local out_dir="$EVIDENCE_ROOT/doctor"
  render_scene "$scratch/cache" populated "$out_dir"
  assert_png_not_blank "$out_dir/populated.png"
  assert_tree_contains "$out_dir/populated.tree.json" \
    "Verify Team Chat" "Quarterly plan is ready" "Draft budget looks good" \
    "Sam Sample" "Alex Example" "Search chats" "Mentions"
  remove_current_scratch
  echo "doctor ok"
  echo "evidence: $out_dir/populated.png"
  echo "evidence: $out_dir/populated.tree.json"
}

reading() {
  ensure_binary
  local scratch
  scratch="$(new_scratch)"
  CURRENT_SCRATCH="$scratch"
  seed_cache "$scratch/cache"
  local out_dir="$EVIDENCE_ROOT/reading"
  render_scene "$scratch/cache" populated "$out_dir"
  assert_png_not_blank "$out_dir/populated.png"
  assert_tree_contains "$out_dir/populated.tree.json" \
    "Verify Team Chat" "Quarterly plan is ready" "Draft budget looks good" \
    "Sam Sample" "Alex Example" "Search chats" "Mentions" "Saved"
  remove_current_scratch
  echo "reading ok"
  echo "evidence: $out_dir/populated.png"
  echo "evidence: $out_dir/populated.tree.json"
}

scenes() {
  ensure_binary
  local scratch
  scratch="$(new_scratch)"
  CURRENT_SCRATCH="$scratch"
  seed_cache "$scratch/cache"
  local out_dir="$EVIDENCE_ROOT/scenes"
  local scene
  for scene in composer emoji avatars signed-out populated collapsed no-panel settings signin signin-timeout signin-done images image-preview call palette view-options; do
    if [ "$scene" = composer ]; then
      OPENTEAMS_RUNE_CACHE_DIR="$scratch/cache" "$BIN" \
        --scene "$scene" \
        --snap "$out_dir/$scene.png" \
        --at 2 --settle --scale 1 \
        --tree "$out_dir/$scene.tree.json" >/dev/null
    else
      render_scene "$scratch/cache" "$scene" "$out_dir"
    fi
    assert_png_not_blank "$out_dir/$scene.png"
    echo "scene ok: $scene"
  done
  assert_tree_contains "$out_dir/populated.tree.json" \
    "Verify Team Chat" "Quarterly plan is ready"
  assert_tree_contains "$out_dir/avatars.tree.json" \
    "Sam Sample" "Jo Sample, Sam Sample" "Quarterly plan is ready" "Profile photo"
  assert_tree_contains "$out_dir/settings.tree.json" "Settings"
  assert_tree_contains "$out_dir/images.tree.json" "Screenshots attached"
  assert_tree_contains "$out_dir/image-preview.tree.json" "Image" "Zoom in" "Zoom out" "Zoom to fit"
  assert_tree_contains "$out_dir/call.tree.json" "Call started" "Call ended" "2h 29m" "Sam Sample" "Alex Example"
  assert_tree_not_contains "$out_dir/call.tree.json" "orgid:fixture" "04000000FIXTURE" "fixture.invalid/call" "fixture-call-id" "wasGcpBotInvited"
  assert_tree_contains "$out_dir/composer.tree.json" "Type a message" "Send" "Insert emoji" "🤣" "🔥"
  assert_tree_contains "$out_dir/palette.tree.json" "Verify Team Chat" "Toggle sidebar" "Mark all as read"
  assert_tree_contains "$out_dir/view-options.tree.json" "Group by sections" "Sort by attention first" "Mark all as read" "Reset filters"
  assert_tree_contains "$out_dir/emoji.tree.json" "Great work" "grinningfacewithsmilingeyes" "faceholdingbacktears" "1f5ff_moyai" "laugh" "heart" "rofl"
  assert_tree_not_contains "$out_dir/emoji.tree.json" "😄" "🥹" "🗿" "1f5ff_moyai 1" "grinningfacewithsmilingeyes 3"
  remove_current_scratch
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
