#!/usr/bin/env python3
import json
import os
import pathlib
import subprocess
import sys
import tempfile

import teams_shortcuts_e2e as fixtures

BIN = os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop")
OUT = pathlib.Path(os.environ.get("NEW_WINDOW_PROOF_OUT", "target/new-window-proof"))
ROW = "popup-item-app-menu-0-2"


def initializations(output):
    return sum(line.startswith("teams-fixture\t") for line in output.splitlines())


def run_case(name, actions):
    with tempfile.TemporaryDirectory() as td:
        base = pathlib.Path(td)
        root, home, cache, syn = [base / part for part in ("root", "home", "cache", "syn")]
        for path in (root, home, cache, syn):
            path.mkdir()
        fixtures.seed(syn, cache)
        script = base / "script.json"
        script.write_text(json.dumps(actions))
        env = os.environ.copy()
        env.update({
            "HOME": str(home),
            "RUNE_DIRS_ROOT": str(root),
            "OPENTEAMS_RUNE_CACHE_DIR": str(cache),
            "OPENTEAMS_RUNE_SYNTHETIC_TEAMS": str(syn),
            "OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS": "50",
            "RUNE_ALLOW_NO_GPU": "1",
            "TZ": "UTC",
        })
        tree_path = base / "tree.json"
        result = subprocess.run([
            BIN, "--teams", "--harness-writes", "--teams-marks", "--no-local-server",
            "--scene", "session", "--settle", "--realtime", "--size", "1440x900", "--scale", "1",
            "--script", str(script), "--tree", str(tree_path),
        ], env=env, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=90)
        output = result.stdout
        (OUT / f"{name}.log").write_text(output)
        tree = json.loads(tree_path.read_text()) if tree_path.exists() else None
        if tree is not None:
            (OUT / f"{name}.tree.json").write_text(json.dumps(tree, indent=2))
        return {"exit": result.returncode, "output": output, "tree": tree}


def row_of(result):
    if result["tree"] is None:
        return None
    return next((element for element in result["tree"].get("elements", []) if element.get("key") == ROW), None)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    failures = []

    def check(name, result, ok, detail):
        count = initializations(result["output"])
        summary = f"exit={result['exit']} initializations={count} {detail}"
        if ok:
            print(f"PASS {name}: {summary}")
        else:
            failures.append(name)
            print(f"FAIL {name}: {summary}", file=sys.stderr)
            print(result["output"][-1200:], file=sys.stderr)

    control = run_case("01-control", [{"t": 0.5, "type": "mark", "name": "done"}])
    check("no-action control initializes one window", control,
          control["exit"] == 0 and initializations(control["output"]) == 1, "")

    menu = run_case("02-native-menu", [
        {"t": 0.5, "menu": "File/NewWindow"},
        {"t": 2.0, "type": "mark", "name": "done"},
    ])
    menu_output = menu["output"].lower()
    check("native File New Window is disabled", menu,
          menu["exit"] != 0 and "disabled" in menu_output and "file/newwindow" in menu_output
          and initializations(menu["output"]) == 1, "")

    shortcut = run_case("03-shortcut", [
        {"t": 0.5, "type": "key", "name": "n", "cmd": True, "shift": True},
        {"t": 2.0, "type": "mark", "name": "done"},
    ])
    check("Ctrl+Shift+N opens no second window", shortcut,
          shortcut["exit"] == 0 and initializations(shortcut["output"]) == 1, "")

    app_menu = run_case("04-app-menu", [
        {"t": 0.5, "type": "click", "key": "app-menu", "wait_s": 10},
        {"t": 1.0, "type": "click", "key": "popup-item-app-menu-0", "wait_s": 10},
        {"t": 1.5, "type": "click", "key": ROW, "wait_s": 10},
        {"t": 2.5, "type": "mark", "name": "done"},
    ])
    row = row_of(app_menu)
    check("in-window New Window row is disabled and inert to picks", app_menu,
          app_menu["exit"] == 0 and initializations(app_menu["output"]) == 1
          and row is not None and row.get("disabled") is True and row.get("focusable") is False,
          f"row={row}")

    deep_link = run_case("05-deep-link", [
        {"t": 0.5, "open_url": "openteams-rune://new-window"},
        {"t": 2.0, "type": "mark", "name": "done"},
    ])
    check("new-window deep link opens no second window", deep_link,
          deep_link["exit"] == 0 and initializations(deep_link["output"]) == 1, "")

    if failures:
        print(f"NEW WINDOW E2E CHECKS FAILED ({len(failures)}/5): {', '.join(failures)}", file=sys.stderr)
        sys.exit(1)
    print("ALL NEW WINDOW E2E CHECKS PASSED (5/5)")


if __name__ == "__main__":
    main()
