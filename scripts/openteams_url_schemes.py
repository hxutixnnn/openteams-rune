#!/usr/bin/env python3
import argparse
import pathlib
import plistlib
import sys

SCHEMES = ("openteams-rune", "msteams")
NAME = "OpenTeams Rune links"
ROLE = "Viewer"
BINARY = b"bplist"


def plist_file(target):
    path = pathlib.Path(target)
    return path / "Contents" / "Info.plist" if path.is_dir() else path


def add_schemes(data):
    types = data.setdefault("CFBundleURLTypes", [])
    entry = next((item for item in types if item.get("CFBundleURLName") == NAME), None)
    if entry is None:
        entry = {"CFBundleURLName": NAME, "CFBundleTypeRole": ROLE, "CFBundleURLSchemes": []}
        types.append(entry)
    schemes = entry.setdefault("CFBundleURLSchemes", [])
    added = [scheme for scheme in SCHEMES if scheme not in schemes]
    schemes.extend(added)
    return added


def main(argv=None):
    parser = argparse.ArgumentParser(description="Add OpenTeams Rune's URL schemes to an app bundle.")
    parser.add_argument("app", help="the .app bundle, or an Info.plist")
    parser.add_argument("--check", action="store_true", help="exit 1 when a scheme is missing, write nothing")
    args = parser.parse_args(argv)
    path = plist_file(args.app)
    if not path.is_file():
        print("no Info.plist at %s" % path, file=sys.stderr)
        return 2
    raw = path.read_bytes()
    fmt = plistlib.FMT_BINARY if raw.startswith(BINARY) else plistlib.FMT_XML
    data = plistlib.loads(raw)
    before = plistlib.dumps(data, fmt=fmt, sort_keys=False)
    added = add_schemes(data)
    after = plistlib.dumps(data, fmt=fmt, sort_keys=False)
    if args.check:
        if added:
            print("missing URL schemes %s in %s" % (", ".join(added), path), file=sys.stderr)
            return 1
        print("URL schemes present in %s" % path)
        return 0
    if after != before:
        path.write_bytes(after)
        print("added URL schemes %s to %s" % (", ".join(added), path))
    else:
        print("URL schemes already present in %s" % path)
    return 0


if __name__ == "__main__":
    sys.exit(main())
