#!/usr/bin/env python3
"""End-to-end proof for the six Teams reports, against a scratch profile and a synthetic cache.

No real account, Keychain, or Teams data is read: every run gets its own RUNE_DIRS_ROOT, HOME and
OPENTEAMS_RUNE_CACHE_DIR, and the Teams cache holds invented chats and generated images only.

  python3 scripts/teams_reports_e2e.py --bin target/debug/opencode-desktop
"""

import argparse
import hashlib
import json
import os
import shutil
import sqlite3
import struct
import subprocess
import sys
import tempfile
import time
import zlib

ACCOUNT = "00000000-0000-0000-0000-0000000000a1"
TENANT = "00000000-0000-0000-0000-0000000000b1"
PROTECTED_URL = "https://us-prod.asyncgw.teams.microsoft.com/v1/objects/1/views/imgpsh_fullsize?name=protected.png"
PUBLIC_URL = "https://media2.giphy.com/media/report/giphy.gif"
REFRESH_URL = "https://statics.teams.cdn.office.net/report/refresh.png"
PROTECTED_RGB = (220, 30, 90)
PUBLIC_RGB = (20, 160, 235)
REFRESH_RGB = (30, 200, 90)

FAILS = []


def check(ok, what, detail=""):
    print(("PASS " if ok else "FAIL ") + what + ((" :: " + detail) if detail and not ok else ""))
    if not ok:
        FAILS.append(what)


def digest(parts):
    return hashlib.sha256("\n".join(parts).encode()).hexdigest()


def png_solid(path, rgb, width=96, height=64):
    raw = b"".join(b"\x00" + bytes(rgb) * width for _ in range(height))

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
    data += chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(data)
    return data


def gif_solid(path, rgb, width=96, height=64):
    out = bytearray(b"GIF89a")
    out += struct.pack("<HHBBB", width, height, 0xF0, 0, 0)
    out += bytes(rgb) + bytes(rgb)
    out += b"\x2c" + struct.pack("<HHHHB", 0, 0, width, height, 0)
    out += b"\x02"
    codes = []
    for _ in range(width * height):
        codes += [4, 1]
    codes.append(5)
    bits, acc, n = bytearray(), 0, 0
    for code in codes:
        acc |= code << n
        n += 3
        while n >= 8:
            bits.append(acc & 0xFF)
            acc >>= 8
            n -= 8
    if n:
        bits.append(acc & 0xFF)
    for i in range(0, len(bits), 255):
        block = bits[i:i + 255]
        out += bytes([len(block)]) + block
    out += b"\x00\x3b"
    with open(path, "wb") as f:
        f.write(out)
    return bytes(out)


def read_png(path):
    data = open(path, "rb").read()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise SystemExit(f"{path}: not a PNG")
    pos, width, height, color, interlace = 8, 0, 0, 0, 0
    idat = b""
    while pos < len(data):
        length = struct.unpack(">I", data[pos:pos + 4])[0]
        kind = data[pos + 4:pos + 8]
        body = data[pos + 8:pos + 8 + length]
        pos += 12 + length
        if kind == b"IHDR":
            width, height, depth, color, _, _, interlace = struct.unpack(">IIBBBBB", body)
            if depth != 8 or interlace != 0:
                raise SystemExit(f"{path}: unsupported PNG depth/interlace")
        elif kind == b"IDAT":
            idat += body
        elif kind == b"IEND":
            break
    channels = {2: 3, 6: 4}.get(color)
    if not channels:
        raise SystemExit(f"{path}: unsupported PNG colour type {color}")
    raw = zlib.decompress(idat)
    stride = width * channels
    rows, prev = [], bytearray(stride)
    at = 0
    for _ in range(height):
        f = raw[at]
        row = bytearray(raw[at + 1:at + 1 + stride])
        at += 1 + stride
        for i in range(stride):
            a = row[i - channels] if i >= channels else 0
            b = prev[i]
            c = prev[i - channels] if i >= channels else 0
            if f == 1:
                row[i] = (row[i] + a) & 0xFF
            elif f == 2:
                row[i] = (row[i] + b) & 0xFF
            elif f == 3:
                row[i] = (row[i] + ((a + b) >> 1)) & 0xFF
            elif f == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                row[i] = (row[i] + pr) & 0xFF
        rows.append(row)
        prev = row
    return width, height, channels, rows


def count_rgb(path, rgb, tolerance=24):
    width, height, channels, rows = read_png(path)
    found = 0
    for y in range(0, height, 2):
        row = rows[y]
        for x in range(0, width, 2):
            at = x * channels
            if all(abs(row[at + i] - rgb[i]) <= tolerance for i in range(3)):
                found += 1
    return found


def envelope(payload):
    return {"version": 1, "accountID": ACCOUNT, "tenantID": TENANT, "payload": payload}


def write_cache(cache, name, payload):
    with open(os.path.join(cache, name), "w", encoding="utf-8") as f:
        json.dump(envelope(payload), f)


def seed_chats(cache, chat_ids, messages):
    chats = []
    for n, chat_id in enumerate(chat_ids):
        chats.append({
            "id": chat_id, "title": "Report Chat" if n == 0 else "Quarterly plan",
            "preview": "An image report", "unread": False, "unread_count": 0,
            "ts": str(1765500000 + n), "folder_id": None,
            "members": [{"id": "8:orgid:00000000-0000-0000-0000-0000000000c1", "name": "Sam Sample"}],
            "muted": False, "thread_type": "chat", "team_name": "", "last_id": "", "last_sender": "",
        })
        write_cache(cache, "chat-%s.json" % digest([chat_id]), messages[chat_id])
    write_cache(cache, "chats.json", chats)
    write_cache(cache, "folders.json", [])


def message(chat_id, msg_id, html, at=1765500000):
    return {
        "id": msg_id, "chat_id": chat_id, "sender_name": "Sam Sample",
        "sender_id": "8:orgid:00000000-0000-0000-0000-0000000000c1",
        "html": html, "arrival": str(at), "client_message_id": None,
        "reactions": [], "links": [], "mentions_me": False, "mentions": [],
        "reply_to": None, "attachments": [], "pinned": False, "compose_time": "", "properties": None,
    }


class Run:
    def __init__(self, binary, root, home, cache, out):
        self.binary, self.root, self.home, self.cache, self.out = binary, root, home, cache, out

    def env(self):
        env = dict(os.environ)
        env.update({
            "RUNE_DIRS_ROOT": self.root,
            "HOME": self.home,
            "OPENTEAMS_RUNE_CACHE_DIR": self.cache,
            "RUNE_ALLOW_NO_GPU": "1",
        })
        return env

    def call(self, args, timeout=180, gui=False):
        command = (["xvfb-run", "-a", self.binary] if gui else [self.binary]) + args
        return subprocess.run(command, env=self.env(), stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT, timeout=timeout, text=True)

    def snap(self, name, extra=(), teams=True, timeout=180):
        png = os.path.join(self.out, name + ".png")
        tree = os.path.join(self.out, name + ".txt")
        args = ["--teams" if teams else "--no-teams", "--snap", png, "--tree", tree,
                "--settle", "--scale", "1", "--size", "1440x900"] + list(extra)
        result = self.call(args, timeout)
        text = open(tree, encoding="utf-8").read() if os.path.exists(tree) else ""
        return result, png, text


def mkdir(path):
    os.makedirs(path, exist_ok=True)
    return path


def scratch(base, name):
    root = mkdir(os.path.join(base, name, "root"))
    home = mkdir(os.path.join(base, name, "home"))
    cache = mkdir(os.path.join(base, name, "cache"))
    mkdir(os.path.join(cache, "images"))
    return root, home, cache


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin", default=os.environ.get("OPENTEAMS_RUNE_BIN", "target/debug/opencode-desktop"))
    parser.add_argument("--out", default="target/teams-reports-evidence")
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    binary = os.path.abspath(args.bin)
    out = mkdir(os.path.abspath(args.out))
    base = tempfile.mkdtemp(prefix="teams-reports-")
    try:
        run_suite(binary, out, base)
    finally:
        if not args.keep:
            shutil.rmtree(base, ignore_errors=True)
    if FAILS:
        print("\n%d check(s) failed: %s" % (len(FAILS), "; ".join(FAILS)))
        return 1
    print("\nall checks passed")
    return 0


def run_suite(binary, out, base):
    chat_id, other_id = "19:report@thread.v2", "19:plan@thread.v2"
    media_dir = mkdir(os.path.join(base, "media"))
    png_solid(os.path.join(media_dir, "protected-image.png"), PROTECTED_RGB)
    gif_solid(os.path.join(media_dir, "giphy.gif"), PUBLIC_RGB)
    png_solid(os.path.join(media_dir, "refresh.png"), REFRESH_RGB)
    with open(os.path.join(media_dir, "media.json"), "w", encoding="utf-8") as f:
        json.dump({PUBLIC_URL: "giphy.gif", PROTECTED_URL: "protected-image.png", REFRESH_URL: "refresh.png"}, f)

    root, home, cache = scratch(base, "media")
    seed_chats(cache, [chat_id, other_id], {
        chat_id: [
            message(chat_id, "m1", '<p>Protected image</p><img src="%s">' % PROTECTED_URL, 1765500000),
            message(chat_id, "m2", '<p>Public GIF</p><img src="%s">' % PUBLIC_URL, 1765500060),
        ],
        other_id: [message(other_id, "m3", "<p>Quarterly plan is ready.</p>", 1765500120)],
    })
    protected = os.path.join(cache, "images", digest([PROTECTED_URL]))
    check(not os.path.exists(protected), "protected image starts uncached")
    media = Run(binary, root, home, cache, out)

    result, png, tree = media.snap("media-fetch", ["--scene", "session", "--teams-media-dir", media_dir])
    check(result.returncode == 0, "media run exits 0", result.stdout[-400:])
    check("Report Chat" in tree and "Public GIF" in tree, "media scene renders the seeded chat")
    check(count_rgb(png, PROTECTED_RGB) > 50, "protected regional image decodes and paints")
    check(os.path.isfile(protected), "protected fetch populates cache")
    os.rename(os.path.join(media_dir, "protected-image.png"), os.path.join(media_dir, "offline.png"))
    check(count_rgb(png, PUBLIC_RGB) > 50, "public GIF fetches through the mock transport and paints")
    cached_public = os.path.join(cache, "images", digest([PUBLIC_URL]))
    check(os.path.exists(cached_public), "fetched public image is saved to the Teams cache")

    gif_solid(os.path.join(media_dir, "giphy.gif"), REFRESH_RGB)
    result, png, tree = media.snap("media-cache", ["--scene", "session", "--teams-media-dir", media_dir])
    check(result.returncode == 0, "cache re-open run exits 0", result.stdout[-400:])
    check(count_rgb(png, PROTECTED_RGB) > 50, "protected image paints without transport after restart")
    check(count_rgb(png, PUBLIC_RGB) > 50, "public image re-opens from cache after a restart")
    check(count_rgb(png, REFRESH_RGB) == 0, "cache wins over a changed mock response")

    seed_chats(cache, [chat_id, other_id], {
        chat_id: [
            message(chat_id, "m1", '<p>Protected image</p><img src="%s">' % PROTECTED_URL, 1765500000),
            message(chat_id, "m2", '<p>Public GIF</p><img src="%s">' % PUBLIC_URL, 1765500060),
            message(chat_id, "m4", '<p>Refreshed image</p><img src="%s">' % REFRESH_URL, 1765500180),
        ],
        other_id: [message(other_id, "m3", "<p>Quarterly plan is ready.</p>", 1765500120)],
    })
    result, png, tree = media.snap("media-refresh", ["--scene", "session", "--teams-media-dir", media_dir])
    check(count_rgb(png, PROTECTED_RGB) > 50, "protected image survives refresh")
    check(result.returncode == 0, "refresh run exits 0", result.stdout[-400:])
    check("Refreshed image" in tree and count_rgb(png, REFRESH_RGB) > 50, "a refreshed message's new image paints")

    root, home, cache = scratch(base, "prefs")
    seed_chats(cache, [chat_id, other_id], {
        chat_id: [message(chat_id, "m1", "<p>Hello from the report chat.</p>", 1765500000)],
        other_id: [message(other_id, "m3", "<p>Quarterly plan is ready.</p>", 1765500120)],
    })
    prefs = Run(binary, root, home, cache, out)
    upstream_rows = ("new-session-start", "new-session-worktree", "auto-accept-permissions",
                     "show-custom-agents", "follow-up-behavior")

    def layout(name, expected):
        result, _, tree = prefs.snap(name, ["--harness-writes", "--scene", "settings"])
        selected = [e["key"] for e in json.loads(tree)["elements"]
                    if e.get("key", "").startswith("interface-mode-") and e.get("itemSelected")]
        check(result.returncode == 0 and selected == ["interface-mode-" + expected], name, selected)
        check(not any("setting-settings-" + key in tree for key in upstream_rows), name + " hides coding rows")
        check(all("setting-settings-" + key in tree for key in ("language", "spellcheck")), name + " retains ordinary rows")
        return tree

    layout("prefs-fresh", "inbox")
    result, _, tree = prefs.snap("prefs-upstream", ["--scene", "settings"], teams=False)
    check(result.returncode == 0 and all("setting-settings-" + key in tree for key in upstream_rows),
          "upstream retains coding rows")
    for teams in (True, False):
        for query in ("agent", "worktree", "permissions", "language"):
            name = "search-" + ("teams-" if teams else "upstream-") + query
            result, _, tree = prefs.snap(name, ["--scene", "settings-search", "--settings-query", query], teams=teams)
            check(result.returncode == 0 and ("settings-search-empty" in tree) == (teams and query != "language"), name)
    for spec, expected in [("fontSize=16", "inbox"), ("tabLayout=horizontal", "top"),
                           ("tabLayout=inbox", "inbox")]:
        run = prefs.call(["--teams", "--harness-writes", "--renderer", "cpu", "--prefs-probe=" + spec], gui=True)
        check(run.returncode == 0, "save " + spec, run.stdout[-400:])
        layout("prefs-after-" + spec, expected)
    tapped = prefs.call(["--teams", "--harness-writes", "--renderer", "cpu",
                         "--prefs-probe=tabLayout=vertical,theme=tokyonight,fontSize=16,language=fr"], 180, gui=True)
    check(tapped.returncode == 0, "preferences write run exits 0", tapped.stdout[-500:])
    db = os.path.join(root, "data", "openteams-rune.debug", "opencode.sqlite")
    check(os.path.exists(db), "Teams profile writes its own database", db)
    check(not os.path.exists(os.path.join(root, "data", "rune-opencode", "opencode.sqlite")),
          "Teams writes no OpenCode database")
    rows = {}
    if os.path.exists(db):
        con = sqlite3.connect(db)
        rows = dict(con.execute("select key, value from state where name='opencode.global.dat'").fetchall())
        con.close()
    saved = rows.get("settings.v3", "")
    rune = rows.get("rune.settings", "")
    language = rows.get("language", "")
    flat = saved.replace(" ", "")
    check('"tabLayout":"vertical"' in flat, "Interface layout saves through the real path", saved[:300])
    check('"tokyonight"' in rune, "Theme saves through the real path", rune[:300])
    check('"fontSize":16' in flat, "Font size saves through the real path", saved[:300])
    check('"fr"' in language, "Language saves through the real path", language[:300])

    dumped = prefs.call(["--teams", "--renderer", "cpu", "--prefs-dump"], 120, gui=True)
    check(dumped.returncode == 0, "preferences load run exits 0", dumped.stdout[-400:])
    loaded = next((l for l in dumped.stdout.splitlines() if l.startswith("{") and "tabLayout" in l), "")
    check('"vertical"' in loaded, "a relaunch loads the saved layout", loaded[:300])
    check('"tokyonight"' in loaded, "a relaunch loads the saved theme", loaded[:300])
    check('"fontSize":16' in loaded, "a relaunch loads the saved font size", loaded[:300])
    check('"fr"' in loaded, "a relaunch loads the saved language", loaded[:300])

    def locale_stamp(locale):
        result, _, tree = prefs.snap("prefs-locale-" + locale, ["--scene", "session", "--language", locale])
        elements = json.loads(tree)["elements"] if result.returncode == 0 and tree else []
        date = next((e.get("text") or "" for e in elements if (e.get("key") or "").startswith("teams-date-label-")), "")
        stamp = next((e.get("text") or "" for e in elements if e.get("key") == "teams-time"), "")
        return result, date, stamp, tree

    previous_tz = os.environ.get("TZ")
    os.environ["TZ"] = "UTC"
    try:
        localized = {locale: locale_stamp(locale) for locale in ("en", "fr", "de", "ja", "ko")}
    finally:
        if previous_tz is None:
            os.environ.pop("TZ", None)
        else:
            os.environ["TZ"] = previous_tz
    check(all(result.returncode == 0 for result, _, _, _ in localized.values()), "Teams locale scenes exit 0")
    expected = {
        "en": ("Dec 12, 2025", "12:40 AM"),
        "fr": ("12 déc. 2025", "00:40"),
        "de": ("12. Dez. 2025", "00:40"),
        "ja": ("2025年12月12日", "0:40"),
        "ko": ("2025년 12월 12일", "오전 12:40"),
    }
    for locale, (date, stamp) in expected.items():
        check(localized[locale][1:3] == (date, stamp),
              "Teams " + locale + " date and time follow the app language", str(localized[locale][1:3]))
    check("Nouvelle conversation" in localized["fr"][3] and "Personnes dans cette conversation" in localized["fr"][3]
          and "New chat" not in localized["fr"][3] and "People in this chat" not in localized["fr"][3],
          "Teams surface labels follow the app language under fr")

    tree = layout("prefs-reopen", "side")
    check("opencode.ai" not in tree, "Teams Settings links nowhere on opencode.ai",
          [l for l in tree.splitlines() if "opencode.ai" in l][:3])
    check("Change the display language for OpenCode" not in tree, "Teams language row names OpenTeams Rune",
          [l for l in tree.splitlines() if "display language" in l][:3])
    check("Keep sessions, terminals" not in tree, "Teams hides the OpenCode background-service row")
    check("Check when OpenCode starts" not in tree, "Teams hides the OpenCode updater row")

    root, home, cache = scratch(base, "isolation")
    seed_chats(cache, [chat_id, other_id], {
        chat_id: [message(chat_id, "m1", "<p>Hello from the report chat.</p>", 1765500000)],
        other_id: [message(other_id, "m3", "<p>Quarterly plan is ready.</p>", 1765500120)],
    })
    iso = Run(binary, root, home, cache, out)

    def probe_args(teams, hold):
        return ["--teams" if teams else "--no-teams", "--harness-writes", "--renderer", "cpu",
                "--prefs-probe=tabLayout=vertical", "--prefs-hold=%d" % hold]

    def probe_json(text):
        return next((json.loads(l) for l in reversed(text.splitlines())
                     if l.startswith("{") and '"on_disk"' in l), {})

    open_proc = subprocess.Popen(["xvfb-run", "-a", binary] + probe_args(False, 2500), env=iso.env(),
                                 stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    time.sleep(0.4)
    teams_proc = subprocess.Popen(["xvfb-run", "-a", binary] + probe_args(True, 2500), env=iso.env(),
                                  stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    open_out, _ = open_proc.communicate(timeout=180)
    teams_out, _ = teams_proc.communicate(timeout=180)
    check(open_proc.returncode == 0 and teams_proc.returncode == 0,
          "concurrent OpenCode-then-Teams probes both finish", (open_out + teams_out)[-500:])
    open_probe, teams_probe = probe_json(open_out), probe_json(teams_out)
    check(open_probe.get("on_disk") is True and teams_probe.get("on_disk") is True,
          "both concurrent runs open their own profile", (open_out + teams_out)[-500:])
    check(open_probe.get("data") != teams_probe.get("data"), "concurrent runs have different data folders",
          "%s vs %s" % (open_probe.get("data"), teams_probe.get("data")))
    check(open_probe.get("instance") != teams_probe.get("instance"), "concurrent runs have different instance ids",
          "%s vs %s" % (open_probe.get("instance"), teams_probe.get("instance")))
    check(teams_probe.get("official") == [], "Teams reads no OpenCode Desktop folders", str(teams_probe.get("official")))
    check(bool(open_probe.get("official")), "OpenCode keeps its OpenCode Desktop import folders",
          str(open_probe.get("official")))
    check(os.path.exists(os.path.join(root, "data", "openteams-rune.debug", "opencode.sqlite")),
          "concurrent Teams run keeps its own database")
    check(os.path.exists(os.path.join(root, "data", "rune-opencode", "opencode.sqlite")),
          "concurrent OpenCode run keeps rune-opencode")

    root, home, cache = scratch(base, "isolation-reverse")
    seed_chats(cache, [chat_id, other_id], {
        chat_id: [message(chat_id, "m1", "<p>Hello from the report chat.</p>", 1765500000)],
        other_id: [message(other_id, "m3", "<p>Quarterly plan is ready.</p>", 1765500120)],
    })
    iso = Run(binary, root, home, cache, out)
    teams_proc = subprocess.Popen(["xvfb-run", "-a", binary] + probe_args(True, 2500), env=iso.env(),
                                  stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    time.sleep(0.4)
    open_proc = subprocess.Popen(["xvfb-run", "-a", binary] + probe_args(False, 2500), env=iso.env(),
                                 stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    teams_out, _ = teams_proc.communicate(timeout=180)
    open_out, _ = open_proc.communicate(timeout=180)
    check(open_proc.returncode == 0 and teams_proc.returncode == 0,
          "concurrent Teams-then-OpenCode probes both finish", (open_out + teams_out)[-500:])
    open_probe, teams_probe = probe_json(open_out), probe_json(teams_out)
    check(open_probe.get("on_disk") is True and teams_probe.get("on_disk") is True,
          "reverse order opens both profiles")
    check(open_probe.get("data") != teams_probe.get("data"), "reverse order keeps different data folders")

    same_a = subprocess.Popen(["xvfb-run", "-a", binary] + probe_args(True, 4000), env=iso.env(),
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    first = {}
    for line in same_a.stdout:
        if line.startswith("{") and '"on_disk"' in line:
            first = json.loads(line)
            break
    same_b = subprocess.Popen(["xvfb-run", "-a", binary] + probe_args(True, 0), env=iso.env(),
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    same_b_out, _ = same_b.communicate(timeout=180)
    same_a_out, _ = same_a.communicate(timeout=180)
    second = probe_json(same_b_out)
    check(first.get("on_disk") is True, "the first Teams copy keeps its profile open", same_a_out[-300:])
    check(same_b.returncode == 0 and second == {},
          "a second Teams copy hands over and never opens the profile (same-app protection)", same_b_out[-300:])
    id_a = iso.call(["--teams", "--instance-print"], 60)
    id_b = iso.call(["--teams", "--instance-print"], 60)
    check(id_a.stdout.strip().splitlines()[-1] == id_b.stdout.strip().splitlines()[-1] != "",
          "two Teams launches share one instance id", id_a.stdout[-200:] + id_b.stdout[-200:])

    bundle = os.path.join(base, "OpenTeams Rune.app", "Contents")
    mkdir(os.path.join(bundle, "MacOS"))
    mkdir(os.path.join(bundle, "Resources"))
    repo = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    icon = os.path.join(repo, "assets", "AppIcon.icns")
    if os.path.exists(icon):
        shutil.copy(icon, os.path.join(bundle, "Resources", "AppIcon.icns"))
    else:
        with open(os.path.join(bundle, "Resources", "AppIcon.icns"), "wb") as f:
            f.write(b"icns")
    fake_exe = os.path.join(bundle, "MacOS", "openteams-rune")
    probe = subprocess.run([binary, "--teams", "--dock-icon-probe=%s" % fake_exe],
                           stdout=subprocess.PIPE, text=True, env=iso.env())
    check('"source":"bundle"' in probe.stdout and "AppIcon.icns" in probe.stdout,
          "a bundle with AppIcon.icns keeps its own Dock icon", probe.stdout)
    os.remove(os.path.join(bundle, "Resources", "AppIcon.icns"))
    probe = subprocess.run([binary, "--teams", "--dock-icon-probe=%s" % fake_exe],
                           stdout=subprocess.PIPE, text=True, env=iso.env())
    check('"source":"embedded-teams"' in probe.stdout, "an unbundled Teams run asks for the OpenTeams mark", probe.stdout)
    probe = subprocess.run([binary, "--no-teams", "--dock-icon-probe=%s" % fake_exe],
                           stdout=subprocess.PIPE, text=True, env=iso.env())
    check('"source":"embedded-opencode"' in probe.stdout, "an unbundled upstream run keeps the OpenCode mark", probe.stdout)

    result, png, tree = media.snap("branding-draft", ["--scene", "draft"])
    check(result.returncode == 0, "New chat scene renders", result.stdout[-400:])
    check("OpenTeams Rune" in tree, "New chat shows the OpenTeams Rune wordmark")
    check("OpenCode" not in tree, "New chat shows no OpenCode wordmark", [l for l in tree.splitlines() if "OpenCode" in l][:5])

    result, png, tree = media.snap("branding-about", ["--scene", "settings-about"])
    check(result.returncode == 0, "About scene renders", result.stdout[-400:])
    check("OpenTeams Rune" in tree, "About shows the OpenTeams Rune wordmark")
    check("opencode.ai" not in tree, "About links to the OpenTeams Rune repository, not opencode.ai",
          [l for l in tree.splitlines() if "opencode.ai" in l][:5])
    check("the open source coding agent" not in tree, "About does not pitch the OpenCode agent")
    check("OpenCode" not in tree and "Third-party notices" in tree, "About links notices without upstream branding")

    result, png, tree = media.snap("branding-upstream", ["--scene", "draft"], teams=False)
    check(result.returncode == 0, "upstream scene renders", result.stdout[-400:])
    check("OpenTeams Rune" not in tree, "upstream mode keeps its own wordmark")


if __name__ == "__main__":
    sys.exit(main())
