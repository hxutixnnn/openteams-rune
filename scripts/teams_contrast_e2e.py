#!/usr/bin/env python3
import argparse
import json
import os
import pathlib
import sqlite3
import subprocess
import sys
import tempfile

REPO = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO / 'scripts'))
import teams_shortcuts_e2e as fixtures
import teams_reports_e2e as reports

BIN = os.environ.get('OPENTEAMS_RUNE_BIN', 'target/debug/opencode-desktop')
OUT = pathlib.Path(os.environ.get('CONTRAST_PROOF_OUT', 'target/contrast-proof'))
TRIGGER = 'setting-settings-color-scheme/control/settings-color-scheme-select-trigger'


def keys_of(tree):
    return {e.get('key') for e in tree.get('elements', []) if e.get('key')}


def text_of(tree):
    return ' '.join((e.get('text') or '') for e in tree.get('elements', []))


def value_of(tree):
    return next((e.get('text') for e in tree.get('elements', []) if TRIGGER + '/value' in e.get('path', '')), None)


def luma(path):
    width, height, channels, rows = reports.read_png(path)
    total = 0.0
    count = 0
    for y in range(0, height, 4):
        row = rows[y]
        for x in range(0, width, 4):
            at = x * channels
            total += 0.2126 * row[at] + 0.7152 * row[at + 1] + 0.0722 * row[at + 2]
            count += 1
    return total / count


def pixel_diff(first, second):
    wa, ha, ca, a = reports.read_png(first)
    wb, hb, cb, b = reports.read_png(second)
    assert (wa, ha, ca) == (wb, hb, cb)
    changed = 0
    strong = 0
    maximum = 0
    for y in range(ha):
        for x in range(wa):
            ia = x * ca
            ib = x * cb
            delta = max(abs(a[y][ia + i] - b[y][ib + i]) for i in range(3))
            changed += delta > 0
            strong += delta > 10
            maximum = max(maximum, delta)
    return changed, strong, maximum


def saved_scheme(dirs):
    db = dirs / 'data' / 'openteams-rune.debug' / 'opencode.sqlite'
    if not db.exists():
        return None
    con = sqlite3.connect(db)
    try:
        rows = dict(con.execute("select key, value from state where name='opencode.global.dat'").fetchall())
    finally:
        con.close()
    raw = rows.get('rune.settings')
    return json.loads(raw).get('appearance') if raw else None


def run(binary, name, actions=None, extra=(), contrast=None, writes=False):
    with tempfile.TemporaryDirectory() as td:
        base = pathlib.Path(td)
        home, dirs, cache, syn = [base / part for part in ('home', 'dirs', 'cache', 'syn')]
        for path in (home, dirs, cache):
            path.mkdir()
        fixtures.seed(syn, cache)
        script = base / 'script.json'
        script.write_text(json.dumps(actions or [{'t': 0.8, 'type': 'mark', 'name': 'done'}]))
        env = os.environ.copy()
        env.update({
            'HOME': str(home),
            'RUNE_DIRS_ROOT': str(dirs),
            'OPENTEAMS_RUNE_CACHE_DIR': str(cache),
            'OPENTEAMS_RUNE_SYNTHETIC_TEAMS': str(syn),
            'OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS': '50',
            'RUNE_ALLOW_NO_GPU': '1',
            'TZ': 'UTC',
        })
        env.pop('RUNE_CONTRAST', None)
        if contrast:
            env['RUNE_CONTRAST'] = contrast
        png = OUT / f'{name}.png'
        tree_path = OUT / f'{name}.tree.json'
        argv = [binary, '--teams', '--no-local-server', '--scene', 'session', '--settle', '--realtime',
                '--size', '1440x900', '--scale', '1', '--script', str(script),
                '--snap', str(png), '--tree', str(tree_path)] + list(extra)
        if writes:
            argv.append('--harness-writes')
        result = subprocess.run(argv, env=env, text=True, stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT, timeout=150)
        (OUT / f'{name}.log').write_text(result.stdout)
        assert result.returncode == 0, (name, result.stdout[-1600:])
        tree = json.loads(tree_path.read_text())
        return {'tree': tree, 'png': png, 'saved': saved_scheme(dirs) if writes else None}


def appearance_actions():
    return [
        {'t': 0.5, 'type': 'click', 'key': 'composer', 'wait_s': 10},
        {'t': 0.9, 'type': 'type', 'text': '/settings'},
        {'t': 1.5, 'type': 'key', 'name': 'Enter'},
        {'t': 2.2, 'type': 'tap', 'key': 'settings-nav-appearance', 'wait_s': 10},
        {'t': 3.0, 'type': 'mark', 'name': 'appearance'},
    ]


def menu_actions():
    return appearance_actions()[:-1] + [
        {'t': 2.8, 'type': 'tap', 'key': 'settings-color-scheme-select-trigger', 'wait_s': 10},
        {'t': 3.6, 'type': 'mark', 'name': 'scheme-menu'},
    ]


def main():
    global OUT
    parser = argparse.ArgumentParser()
    parser.add_argument('--bin', default=BIN)
    parser.add_argument('--out', default=str(OUT))
    args = parser.parse_args()
    OUT = pathlib.Path(args.out)
    OUT.mkdir(parents=True, exist_ok=True)
    binary = os.path.abspath(args.bin)

    light = run(binary, '01-light', extra=('--scheme', 'light'))
    assert luma(light['png']) > 240 and 'Shortcuts Team' in text_of(light['tree'])
    print('PASS light scheme paints a light Teams session')

    dark = run(binary, '02-dark', extra=('--scheme', 'dark'))
    assert luma(dark['png']) < 40 and 'Shortcuts Team' in text_of(dark['tree'])
    print('PASS dark scheme paints a dark Teams session')

    night = run(binary, '03-night-sky', extra=('--scheme', 'dark'), contrast='night-sky')
    assert luma(night['png']) < 20
    assert reports.count_rgb(night['png'], (0, 0, 0), 8) > 250000
    assert reports.count_rgb(night['png'], (255, 255, 255), 8) > 100
    assert reports.count_rgb(night['png'], (214, 180, 253), 12) > 0
    print('PASS night-sky system contrast paints its window, text, and highlight colors')

    desert = run(binary, '04-desert', extra=('--scheme', 'light'), contrast='desert')
    assert luma(desert['png']) > 220
    assert reports.count_rgb(desert['png'], (255, 250, 239), 8) > 250000
    assert reports.count_rgb(desert['png'], (144, 57, 9), 12) > 0
    print('PASS desert system contrast paints its window and highlight colors')

    increased = run(binary, '05-increased', extra=('--scheme', 'dark', '--prefer', 'increase-contrast'))
    changed, strong, maximum = pixel_diff(dark['png'], increased['png'])
    assert changed >= 100 and strong >= 100 and maximum >= 40, (changed, strong, maximum)
    print(f'PASS increased contrast changes real pixels: changed={changed} strong={strong} max={maximum}')

    appearance = run(binary, '06-appearance', appearance_actions(), ('--scheme', 'dark'), writes=True)
    keys = keys_of(appearance['tree'])
    assert 'setting-settings-color-scheme' in keys and 'settings-color-scheme-select-trigger' in keys
    assert value_of(appearance['tree']) == 'Dark'
    print('PASS Appearance shows the Color scheme selector with the current Dark value')

    menu = run(binary, '07-scheme-menu', menu_actions(), ('--scheme', 'dark'), writes=True)
    keys = keys_of(menu['tree'])
    assert {'popup-item-system', 'popup-item-light', 'popup-item-dark'} <= keys
    print('PASS Color scheme menu offers System, Light, and Dark')

    selected_actions = menu_actions()[:-1] + [
        {'t': 3.4, 'type': 'tap', 'key': 'popup-item-light', 'wait_s': 10},
        {'t': 4.2, 'type': 'mark', 'name': 'scheme-light'},
    ]
    selected = run(binary, '08-select-light', selected_actions, ('--scheme', 'dark'), writes=True)
    assert value_of(selected['tree']) == 'Light'
    assert luma(selected['png']) > 240
    assert selected['saved'] == 'light', selected['saved']
    print('PASS selecting Light updates the control, pixels, and persisted settings')

    settings_night = run(binary, '09-settings-night', appearance_actions(), ('--scheme', 'dark'), contrast='night-sky', writes=True)
    assert value_of(settings_night['tree']) == 'Dark'
    assert reports.count_rgb(settings_night['png'], (0, 0, 0), 8) > 250000
    assert reports.count_rgb(settings_night['png'], (214, 180, 253), 12) > 0
    print('PASS system contrast also paints the Appearance settings surface')

    print('ALL CONTRAST E2E CHECKS PASSED (9/9)')


if __name__ == '__main__':
    main()
