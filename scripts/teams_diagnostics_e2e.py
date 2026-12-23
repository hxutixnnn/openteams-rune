#!/usr/bin/env python3
"""End-to-end proof for the Help menu's diagnostics destinations, on a scratch profile.

Every run gets its own RUNE_DIRS_ROOT, HOME and OPENTEAMS_RUNE_CACHE_DIR, and the Teams cache
holds invented chats only. HARNESS_OPEN_EXTERNAL_LOG records each external open and each reveal
instead of making it, so no browser opens and no file manager shows anything.

  python3 scripts/teams_diagnostics_e2e.py --bin target/debug/opencode-desktop
"""

import argparse
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import zipfile

import teams_shortcuts_e2e as fixtures

TEAMS_REPO = "https://github.com/hxutixnnn/openteams-rune"
TEAMS_ISSUES = "https://github.com/hxutixnnn/openteams-rune/issues"
TEAMS_FEEDBACK = "https://github.com/hxutixnnn/openteams-rune/issues/new?labels=enhancement"
TEAMS_BUG = "https://github.com/hxutixnnn/openteams-rune/issues/new?labels=bug"
UPSTREAM_FEEDBACK = (
    "https://github.com/anomalyco/opencode/issues/new?template=feature-request.yml",
    "https://github.com/anomalyco/opencode-rune/issues/new?labels=enhancement",
)
UPSTREAM_BUG = (
    "https://github.com/anomalyco/opencode/issues/new?template=bug-report.yml",
    "https://github.com/anomalyco/opencode-rune/issues/new?labels=bug",
)
HELP_SUBMENU = "popup-item-app-menu-5"
SHARE_ROW = "popup-item-app-menu-5-5"
BUG_ROW = "popup-item-app-menu-5-6"


def inspect_archive(path):
    with zipfile.ZipFile(path) as archive:
        entries = archive.namelist()
        read = lambda name: json.loads(archive.read(name)) if name in entries else None
        return {"entries": entries, "manifest": read("manifest.json"), "system": read("system.json")}


def run_case(bin_path, out, name, actions, teams):
    with tempfile.TemporaryDirectory() as td:
        base = pathlib.Path(td)
        root, home, cache, syn = [base / part for part in ("root", "home", "cache", "syn")]
        for path in (root, home, cache, syn):
            path.mkdir()
        fixtures.seed(syn, cache)
        script = base / "script.json"
        script.write_text(json.dumps(actions))
        external = root / "external.jsonl"
        env = os.environ.copy()
        env.update({
            "HOME": str(home),
            "RUNE_DIRS_ROOT": str(root),
            "OPENTEAMS_RUNE_CACHE_DIR": str(cache),
            "OPENTEAMS_RUNE_SYNTHETIC_TEAMS": str(syn),
            "OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS": "50",
            "HARNESS_OPEN_EXTERNAL_LOG": str(external),
            "RUNE_ALLOW_NO_GPU": "1",
            "TZ": "UTC",
        })
        tree_path = base / "tree.json"
        argv = [bin_path]
        if teams:
            argv.append("--teams")
        argv += ["--harness-writes", "--no-local-server", "--scene", "session", "--settle",
                 "--realtime", "--size", "1440x900", "--scale", "1", "--script", str(script),
                 "--tree", str(tree_path)]
        result = subprocess.run(argv, env=env, text=True, stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT, timeout=120)
        out.mkdir(parents=True, exist_ok=True)
        (out / f"{name}.log").write_text(result.stdout)
        if tree_path.exists():
            (out / f"{name}.tree.json").write_text(tree_path.read_text())
        records = []
        if external.exists():
            records = [json.loads(line) for line in external.read_text().splitlines() if line.strip()]
        archives = sorted(root.rglob("*.zip"))
        return {
            "exit": result.returncode,
            "output": result.stdout,
            "records": records,
            "archives": [str(path) for path in archives],
            "downloads": str(root / "downloads"),
            "archive": inspect_archive(archives[0]) if archives else None,
        }


def opens(result, kind="openExternal"):
    return [record.get("url") for record in result["records"] if record.get("kind") == kind]


def reveals(result):
    return [record.get("path") for record in result["records"] if record.get("kind") == "reveal"]


def open_actions(menu):
    return [{"t": 0.5, "menu": menu}, {"t": 2.0, "type": "mark", "name": "done"}]


def window_actions(row):
    return [
        {"t": 0.5, "type": "click", "key": "app-menu", "wait_s": 10},
        {"t": 1.0, "type": "click", "key": HELP_SUBMENU, "wait_s": 10},
        {"t": 1.5, "type": "click", "key": row, "wait_s": 10},
        {"t": 2.5, "type": "mark", "name": "done"},
    ]


def export_actions():
    return [{"t": 0.5, "menu": "Help/ExportLogs"}, {"t": 6.0, "type": "mark", "name": "done"}]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin", default=os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop"))
    parser.add_argument("--out", default=os.environ.get("DIAGNOSTICS_PROOF_OUT", "target/diagnostics-proof"))
    args = parser.parse_args()
    out = pathlib.Path(args.out)
    failures = []

    def check(name, result, ok, detail=""):
        summary = f"exit={result['exit']} opens={opens(result)} reveals={reveals(result)} {detail}".strip()
        if ok:
            print(f"PASS {name}: {summary}")
        else:
            failures.append(name)
            print(f"FAIL {name}: {summary}", file=sys.stderr)
            print(result["output"][-1200:], file=sys.stderr)

    native_cases = (
        ("01-teams-native-feedback", "Help/ShareFeedback", (TEAMS_FEEDBACK,), True),
        ("02-teams-native-bug", "Help/ReportBug", (TEAMS_BUG,), True),
        ("03-teams-native-documentation", "Help/Documentation", (TEAMS_REPO,), True),
        ("04-teams-native-support", "Help/SupportForum", (TEAMS_ISSUES,), True),
        ("05-upstream-native-feedback", "Help/ShareFeedback", UPSTREAM_FEEDBACK, False),
        ("06-upstream-native-bug", "Help/ReportBug", UPSTREAM_BUG, False),
    )
    for name, menu, allowed, teams in native_cases:
        result = run_case(args.bin, out, name, open_actions(menu), teams)
        recorded = opens(result)
        check(name, result,
              result["exit"] == 0 and len(recorded) == 1 and recorded[0] in allowed
              and reveals(result) == [])

    for name, row, expected in (
        ("07-teams-window-feedback", SHARE_ROW, TEAMS_FEEDBACK),
        ("08-teams-window-bug", BUG_ROW, TEAMS_BUG),
    ):
        result = run_case(args.bin, out, name, window_actions(row), True)
        check(name, result, result["exit"] == 0 and opens(result) == [expected] and reveals(result) == [])

    export = run_case(args.bin, out, "09-teams-export-logs", export_actions(), True)
    archives = export["archives"]
    archive = export["archive"] or {}
    manifest = archive.get("manifest") or {}
    system = archive.get("system") or {}
    identity = (system.get("app") or {}).get("name")
    check("09-teams-export-logs", export,
          export["exit"] == 0
          and len(archives) == 1
          and pathlib.Path(archives[0]).parent == pathlib.Path(export["downloads"])
          and [os.path.realpath(path) for path in reveals(export)]
          == [os.path.realpath(path) for path in archives]
          and opens(export) == []
          and manifest.get("name") == "OpenTeams Rune"
          and manifest.get("redaction_applied") is True
          and identity == "OpenTeams Rune",
          f"archive={archives} identity={identity} "
          f"manifest_name={manifest.get('name')} redaction_applied={manifest.get('redaction_applied')}")

    if failures:
        print(f"DIAGNOSTICS E2E CHECKS FAILED ({len(failures)}/9): {', '.join(failures)}", file=sys.stderr)
        sys.exit(1)
    print("ALL DIAGNOSTICS E2E CHECKS PASSED (9/9)")


if __name__ == "__main__":
    main()
