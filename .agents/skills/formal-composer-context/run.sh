#!/bin/bash
set -uo pipefail

SKILL_DIR="$(cd "$(dirname "$0")" && pwd)"
MODEL_DIR="$SKILL_DIR/model"
REPO_ROOT="$(cd "$SKILL_DIR/../../.." && pwd)"
TOOLS_DIR="$REPO_ROOT/target/formal-tools"
JAR="$TOOLS_DIR/tla2tools.jar"
JAR_URL="https://github.com/tlaplus/tlaplus/releases/download/v1.8.0/tla2tools.jar"
JAR_SHA256="28db9aefb82351b746c3d87cfab58a9c82ae704ebcc9ee7544b79e68462d6f1b"
LOG_DIR="$REPO_ROOT/target/verify-artifacts/formal"

ensure_jar() {
  mkdir -p "$TOOLS_DIR"
  if [ ! -f "$JAR" ]; then
    echo "fetching pinned tla2tools v1.8.0"
    curl -sSL -o "$JAR.tmp" "$JAR_URL"
    mv "$JAR.tmp" "$JAR"
  fi
  local actual
  actual="$(shasum -a 256 "$JAR" | awk '{print $1}')"
  if [ "$actual" != "$JAR_SHA256" ]; then
    echo "tla2tools checksum mismatch: $actual" >&2
    return 2
  fi
  if ! java -version >/dev/null 2>&1; then
    echo "java not found on PATH" >&2
    return 2
  fi
}

run_one() {
  local spec="$1"
  local invariant="$2"
  local work log code
  work="$(mktemp -d "${TMPDIR:-/tmp}/ot-formal-XXXXXX")"
  log="$LOG_DIR/$spec-$invariant.log"
  mkdir -p "$LOG_DIR"
  cp "$MODEL_DIR/$spec.tla" "$work/"
  printf 'SPECIFICATION Spec\nINVARIANT %s\nCHECK_DEADLOCK FALSE\n' "$invariant" > "$work/$spec.cfg"
  (cd "$work" && timeout 300 java -XX:+UseParallelGC -jar "$JAR" -workers 4 -cleanup "$spec") >"$log" 2>&1
  code=$?
  rm -rf "$work"
  local verdict="PASS"
  if grep -q "Invariant.*violated" "$log"; then
    verdict="FAIL"
  elif [ "$code" -ne 0 ]; then
    verdict="ERROR"
  fi
  local states
  states="$(grep -Eo '[0-9]+ states generated' "$log" | tail -1 || true)"
  echo "$spec $invariant $verdict ${states:-} log=$log"
  if [ "$verdict" = "FAIL" ]; then
    grep -E "^State [0-9]+:" "$log" | head -20 || true
  fi
  if [ "$verdict" = "ERROR" ]; then
    tail -20 "$log"
    return 2
  fi
  if [ "$verdict" = "FAIL" ]; then
    return 1
  fi
  return 0
}

faithful() {
  ensure_jar || return 2
  local rc=0
  run_one ComposerContext NoBadSend || rc=$?
  [ "$rc" -eq 2 ] && return 2
  run_one ComposerContext NoSilentEdit || rc=$?
  [ "$rc" -eq 2 ] && return 2
  run_one ComposerContext NoBadClear || rc=$?
  [ "$rc" -eq 2 ] && return 2
  run_one ComposerContext SingleFlight || rc=$?
  [ "$rc" -eq 2 ] && return 2
  return "$rc"
}

fixed() {
  ensure_jar || return 2
  local rc=0
  run_one ComposerContextFixed NoBadSend || rc=$?
  [ "$rc" -eq 2 ] && return 2
  run_one ComposerContextFixed NoSilentEdit || rc=$?
  [ "$rc" -eq 2 ] && return 2
  run_one ComposerContextFixed NoBadClear || rc=$?
  [ "$rc" -eq 2 ] && return 2
  run_one ComposerContextFixed SingleFlight || rc=$?
  [ "$rc" -eq 2 ] && return 2
  return "$rc"
}

broken() {
  ensure_jar || return 2
  local rc=0
  run_one ComposerContextBroken SingleFlight || rc=$?
  if [ "$rc" -eq 1 ]; then
    echo "broken variant caught as expected"
    return 0
  fi
  if [ "$rc" -eq 0 ]; then
    echo "broken variant was NOT caught" >&2
    return 2
  fi
  return "$rc"
}

all() {
  local rc=0
  echo "== faithful (current code model) =="
  faithful; rc=$?
  if [ "$rc" -eq 2 ]; then
    return 2
  fi
  echo "faithful exit: $rc (1 means recorded findings reproduced)"
  local faithful_rc="$rc"
  echo "== fixed variant =="
  fixed; rc=$?
  if [ "$rc" -ne 0 ]; then
    echo "fixed variant did not pass cleanly" >&2
    return 2
  fi
  echo "== broken variant (single-flight guard removed in model) =="
  broken || return 2
  if [ "$faithful_rc" -eq 1 ]; then
    echo "summary: faithful findings reproduced, fixed variant passes, broken variant caught"
    return 0
  fi
  echo "summary: faithful verdict changed since the sync commit. Update the skill findings only after confirming the code change was intended." >&2
  return 2
}

case "${1:-all}" in
  faithful) faithful ;;
  fixed) fixed ;;
  broken) broken ;;
  all) all ;;
  *) echo "usage: run.sh [faithful|fixed|broken|all]" >&2; exit 2 ;;
esac
