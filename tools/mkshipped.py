"""Lay out the screensaver's files as they ship inside OpenRCT2's data folder, for an engine release.

Usage: python tools/mkshipped.py OUT --rct PROGRAM

Writes into OUT (a data folder, or an empty folder merged into one later):
  plugin/rct-screensaver.js            the plugin; the patched engine loads plugins from <data>/plugin
  plugin/rct-screensaver/icons/*.png   its icons (the overlay looks there after the user plugin folder)
  screensaver/rct (rct.exe)            the generator: the joined Rust program (rewrite/rct), which the engine
                                       runs when no generator.json names one
  screensaver/tools/data/              its data (it finds its folder from tools/data/nedesigns.json)
  screensaver/parks/                   the shipped park profiles
  screensaver/plugin/dist/companion-host.js   the host the generator wraps parks' scripts in
A file of the same name in the user's plugin folder replaces the shipped plugin (mksequence --install
puts the source tree's copy there).
"""
import argparse, os, shutil, stat, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def copy(src, dst):
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    shutil.copy2(src, dst)


def lay_out(out, rct):
    plugin = os.path.join(ROOT, "plugin", "dist", "rct-screensaver.js")
    host = os.path.join(ROOT, "plugin", "dist", "companion-host.js")
    for need in (plugin, host):
        if not os.path.isfile(need):
            raise SystemExit("missing %s: build the plugin first (npm run build in plugin/)" % need)
    name = os.path.basename(rct)
    if not os.path.isfile(rct) or name not in ("rct", "rct.exe"):
        raise SystemExit("%s is not the generator program (rct or rct.exe: cargo build --release -p rct in rewrite/)"
                         % rct)
    copy(plugin, os.path.join(out, "plugin", "rct-screensaver.js"))
    icons = os.path.join(out, "plugin", "rct-screensaver", "icons")
    if os.path.isdir(icons):
        shutil.rmtree(icons)
    shutil.copytree(os.path.join(ROOT, "plugin", "icons"), icons)
    ship = os.path.join(out, "screensaver")
    if os.path.isdir(ship):
        shutil.rmtree(ship)
    program = os.path.join(ship, name)
    copy(rct, program)
    os.chmod(program, os.stat(program).st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    shutil.copytree(os.path.join(ROOT, "tools", "data"), os.path.join(ship, "tools", "data"),
                    ignore=shutil.ignore_patterns("__pycache__"))
    shutil.copytree(os.path.join(ROOT, "parks"), os.path.join(ship, "parks"))
    copy(host, os.path.join(ship, "plugin", "dist", "companion-host.js"))
    copy(os.path.join(ROOT, "LICENSE"), os.path.join(ship, "LICENSE"))
    count = sum(len(files) for _, _, files in os.walk(out))
    print("laid out %d files in %s" % (count, out))


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("out", help="the folder to write (OpenRCT2's data folder, or one merged into it)")
    ap.add_argument("--rct", required=True, help="the generator program built for the target (rct, or rct.exe)")
    args = ap.parse_args()
    lay_out(args.out, args.rct)


if __name__ == "__main__":
    sys.exit(main())
