#!/usr/bin/env python3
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
TEAMS_REPORT = "https://github.com/hxutixnnn/openteams-rune/issues/new?labels=bug"
MICROSOFT_FEEDBACK = "https://feedbackportal.microsoft.com/feedback/forum/ad198462-1c1c-ec11-b6e7-0022481f8472"
UPSTREAM_DOCS = "https://opencode.ai/docs"
UPSTREAM_SUPPORT = "https://discord.com/invite/opencode"
UPSTREAM_FEEDBACK_STABLE = "https://github.com/anomalyco/opencode/issues/new?template=feature-request.yml"
UPSTREAM_BUG_STABLE = "https://github.com/anomalyco/opencode/issues/new?template=bug-report.yml"
UPSTREAM_FEEDBACK_DEV = "https://github.com/anomalyco/opencode-rune/issues/new?labels=enhancement"
UPSTREAM_BUG_DEV = "https://github.com/anomalyco/opencode-rune/issues/new?labels=bug"
HELP_SUBMENU = "popup-item-app-menu-5"
WINDOW_ROWS = {
    "documentation": "popup-item-app-menu-5-0",
    "support": "popup-item-app-menu-5-1",
    "report": "popup-item-app-menu-5-3",
    "github": "popup-item-app-menu-5-4",
    "feedbackMicrosoft": "popup-item-app-menu-5-5",
    "feedback": "popup-item-app-menu-5-6",
    "bug": "popup-item-app-menu-5-7",
}
STRUCTURED = {
    "perf.json",
    "perf/rune-perf-v1.json",
    "system.json",
    "settings.json",
    "plugins.json",
    "servers.json",
    "browser.json",
    "crash.json",
}
SECRET_LOG = "teams-diag-secret.log"
SECRET_BODY = (
    "MIIBOgIBAAJBAKj34GkxFhD90vcNLYLInFEX6Ppy1tPf9Cnzj4p4WGeKLs1Pt8QuKUpRKfFLfRYC9AIKjbJTWit"
    "+CqvjWYzvQwECAwEAAQJAIJLixBy2qpFoS4DSmoEm"
)
SECRET_PEM = (
    "rune: planted private key follows\n"
    "-----BEGIN RSA PRIVATE KEY-----\n"
    f"{SECRET_BODY}\n"
    "o1q82s7MZ/PPvS0E1ieY1CwgPkzt4wY=\n"
    "-----END RSA PRIVATE KEY-----\n"
)


def inspect_archive(path):
    with zipfile.ZipFile(path) as archive:
        entries = archive.namelist()
        read_json = lambda name: json.loads(archive.read(name)) if name in entries else None
        texts = {name: archive.read(name).decode("utf-8", "replace") for name in entries}
        return {
            "entries": entries,
            "manifest": read_json("manifest.json"),
            "system": read_json("system.json"),
            "texts": texts,
        }


def run_case(bin_path, out, name, actions, teams, plant_secret=False):
    with tempfile.TemporaryDirectory() as td:
        base = pathlib.Path(td)
        root, home, cache, syn = [base / part for part in ("root", "home", "cache", "syn")]
        for path in (root, home, cache, syn):
            path.mkdir()
        fixtures.seed(syn, cache)
        if plant_secret:
            for log_id in ("openteams-rune.debug", "openteams-rune"):
                logs = root / "logs" / log_id
                logs.mkdir(parents=True)
                (logs / SECRET_LOG).write_text(SECRET_PEM)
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
        argv = [bin_path, "--teams" if teams else "--no-teams",
                "--harness-writes", "--no-local-server", "--scene", "session", "--settle",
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


def opens(result):
    return [record.get("url") for record in result["records"] if record.get("kind") == "openExternal"]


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


def upstream_urls(channel):
    if channel == "stable":
        return UPSTREAM_FEEDBACK_STABLE, UPSTREAM_BUG_STABLE
    return UPSTREAM_FEEDBACK_DEV, UPSTREAM_BUG_DEV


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

    def single(name, result, expected):
        recorded = opens(result)
        check(name, result,
              result["exit"] == 0 and len(recorded) == 1 and recorded[0] == expected
              and reveals(result) == [])

    export = run_case(args.bin, out, "00-teams-export-logs", export_actions(), True, plant_secret=True)
    archive = export["archive"] or {}
    manifest = archive.get("manifest") or {}
    system = archive.get("system") or {}
    texts = archive.get("texts") or {}
    identity = (system.get("app") or {}).get("name")
    channel = manifest.get("channel")
    included = manifest.get("included") or []
    secret_entry = next((name for name in texts if name.endswith(SECRET_LOG)), None)
    listed_secret = any(name.endswith(SECRET_LOG) for name in included)
    secret_text = texts.get(secret_entry, "")
    leaks = sorted(name for name, text in texts.items() if SECRET_BODY in text)
    entries = set(archive.get("entries") or [])
    archives = export["archives"]
    check("00-teams-export-logs", export,
          export["exit"] == 0
          and len(archives) == 1
          and pathlib.Path(archives[0]).parent == pathlib.Path(export["downloads"])
          and [os.path.realpath(path) for path in reveals(export)]
          == [os.path.realpath(path) for path in archives]
          and opens(export) == []
          and manifest.get("schema") == "opencode.debug.manifest.v2"
          and manifest.get("name") == "OpenTeams Rune"
          and manifest.get("redaction_applied") is True
          and listed_secret
          and identity == "OpenTeams Rune"
          and STRUCTURED <= entries
          and STRUCTURED <= set(included)
          and secret_entry is not None
          and "<REDACTED_PRIVATE_KEY>" in secret_text
          and leaks == [],
          f"channel={channel} archive={archives} identity={identity} "
          f"manifest_name={manifest.get('name')} listed_secret={listed_secret} "
          f"structured={sorted(STRUCTURED - entries)} secret_entry={secret_entry} leaks={leaks}")

    feedback_url, bug_url = upstream_urls(channel)
    print(f"channel={channel} upstream feedback={feedback_url} bug={bug_url}")

    native_cases = (
        ("01-teams-native-feedback", "Help/ShareFeedback", TEAMS_FEEDBACK, True),
        ("02-teams-native-bug", "Help/ReportBug", TEAMS_BUG, True),
        ("03-teams-native-documentation", "Help/Documentation", TEAMS_REPO, True),
        ("04-teams-native-support", "Help/SupportForum", TEAMS_ISSUES, True),
        ("05-teams-native-report", "Help/ReportProblem", TEAMS_REPORT, True),
        ("05b-teams-native-microsoft-feedback", "Help/FeedbackMicrosoft", MICROSOFT_FEEDBACK, True),
        ("06-upstream-native-feedback", "Help/ShareFeedback", feedback_url, False),
        ("07-upstream-native-bug", "Help/ReportBug", bug_url, False),
        ("08-upstream-native-documentation", "Help/Documentation", UPSTREAM_DOCS, False),
        ("09-upstream-native-support", "Help/SupportForum", UPSTREAM_SUPPORT, False),
        ("10-upstream-native-report", "Help/ReportProblem", bug_url, False),
    )
    for name, menu, expected, teams in native_cases:
        single(name, run_case(args.bin, out, name, open_actions(menu), teams), expected)

    window_cases = (
        ("11-teams-window-report", "report", TEAMS_REPORT),
        ("12-teams-window-documentation", "documentation", TEAMS_REPO),
        ("13-teams-window-support", "support", TEAMS_ISSUES),
        ("14-teams-window-github", "github", TEAMS_REPO),
        ("14b-teams-window-microsoft-feedback", "feedbackMicrosoft", MICROSOFT_FEEDBACK),
        ("15-teams-window-feedback", "feedback", TEAMS_FEEDBACK),
        ("16-teams-window-bug", "bug", TEAMS_BUG),
    )
    for name, row, expected in window_cases:
        single(name, run_case(args.bin, out, name, window_actions(WINDOW_ROWS[row]), True), expected)

    if failures:
        print(f"DIAGNOSTICS E2E CHECKS FAILED ({len(failures)}/19): {', '.join(failures)}", file=sys.stderr)
        sys.exit(1)
    print("ALL DIAGNOSTICS E2E CHECKS PASSED (19/19)")


if __name__ == "__main__":
    main()
