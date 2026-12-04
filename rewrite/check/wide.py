#!/usr/bin/env python3
"""The Python tools and `rct` side by side on a wider set of inputs than the call suites: every tool's command
line, more option sets, the live tasks the game starts, bundles, the importer, and failure cases, on a data folder
of parks the suites never saw. Each command runs once per implementation in a work folder of its own (the work
folder is also its current directory), then exit codes, printed output and every written file are compared as
sidebyside.py compares them.

    python3 rewrite/check/wide.py --rct PATH --data DIR [--shipped DIR] [--only TEXT] [--work DIR]

DIR holds `wide.toml` (a playlist with paths relative to it), `parks/` and `zips/` (see `setup()` for what the
cases expect). --shipped also runs rct from a data folder laid out by tools/mkshipped.py, without
RCT_SCREENSAVER_ROOT, as the game runs it, and compares that with the Python too.
Prints one line per case and a SUMMARY; exit status 1 on any difference.
"""
import argparse, json, os, shutil, stat, sys, time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from sidebyside import ROOT, comparable as text_comparable, normal, scrub, tree  # noqa: E402

DROP = ("cache/code.txt",  # the program's identity: differs by design
        "user/screensaver/park-cache/names.json", "user2/screensaver/park-cache/names.json",  # file times
        "x.bin")  # unzstd's output for a bad input: the Python leaves an empty file, rct none


def comparable(rel, data, work):
    """As sidebyside.py compares, but JSON parsed before paths are made alike (its path rewrite can break a
    JSON string holding an escaped quote), run times left out too, and PNGs by their pixels."""
    if rel.endswith(".json"):
        try:
            obj = json.loads(data.decode("utf-8"))
        except ValueError:
            return text_comparable(rel, data, work)
        obj = scrub(obj)
        for drop in ("seconds",):
            obj = _drop(obj, drop)
        if rel.endswith("generator.json") and isinstance(obj, dict):
            obj.pop("python", None), obj.pop("script", None)
        return normal(json.dumps(obj, sort_keys=True, ensure_ascii=False), work)
    if rel.endswith(".zip"):  # members compared as files are, not one deflater's bytes
        import io
        import zipfile
        try:
            z = zipfile.ZipFile(io.BytesIO(data))
            return [(n, comparable(n, z.read(n), work)) for n in sorted(z.namelist())]
        except zipfile.BadZipFile:
            return data
    if rel.endswith(".png"):
        try:
            from PIL import Image
            import io
            im = Image.open(io.BytesIO(data))
            return (im.size, im.mode, im.tobytes())
        except ImportError:
            pass
    if rel.endswith(".park") and data[:4] == b"PARK":
        import gzip
        import struct
        csize = struct.unpack_from("<Q", data, 28)[0]
        n = struct.unpack_from("<I", data, 12)[0]
        if struct.unpack_from("<I", data, 24)[0] == 1:  # gzip: the content, not one deflater's bytes
            return data[:28] + data[36:64 + 20 * n] + gzip.decompress(data[64 + 20 * n:64 + 20 * n + csize])
    return text_comparable(rel, data, work)


def _drop(value, key):
    if isinstance(value, dict):
        return {k: _drop(v, key) for k, v in value.items() if k != key}
    if isinstance(value, list):
        return [_drop(v, key) for v in value]
    return value

PL = "{D}/wide.toml"
U = ["--user-dir", "{W}/user", "--force"]


def setup(data):
    """Derived inputs in the data folder: playlists that differ from wide.toml in one top-level key, a bad
    TOML, a truncated park, a fake OpenRCT2 whose convert copies a known park, park lists for the gallery."""
    base = (data / "wide.toml").read_text(encoding="utf-8")
    (data / "wide-shuffle.toml").write_text(base.replace('order = "playlist"', 'order = "shuffle"')
                                            .replace('"Wide Check"', '"Wide Shuffle"'), encoding="utf-8")
    (data / "wide-grid.toml").write_text('name = "Wide Grid"\n[views]\nmethod = "grid"\n\n[[park]]\n'
                                         'file = "parks/211010-rct2-alex-zarathustra-evergreen_gardens.park"\n',
                                         encoding="utf-8")
    (data / "bad.toml").write_text('name = "Bad"\n[[park]\nfile = 3\n', encoding="utf-8")
    (data / "empty.toml").write_text('name = "Empty"\n', encoding="utf-8")
    (data / "missing-park.toml").write_text('name = "Missing"\n[[park]]\nfile = "parks/nope.park"\n', encoding="utf-8")
    src = data / "parks" / "211010-rct2-alex-zarathustra-evergreen_gardens.park"
    bad = data / "broken"
    bad.mkdir(exist_ok=True)
    (bad / "cut.park").write_bytes(src.read_bytes()[:5000])
    (bad / "garbage.park").write_bytes(b"PARK" + bytes(range(256)) * 4)
    (data / "broken.toml").write_text('name = "Broken"\n[[park]]\nfile = "parks/211010-rct2-alex-zarathustra-'
                                      'evergreen_gardens.park"\n\n[[park]]\nfile = "broken/cut.park"\n', encoding="utf-8")
    (data / "outside.toml").write_text('name = "Outside"\n[[park]]\nfile = "parks/211010-rct2-alex-zarathustra-'
                                       'evergreen_gardens.park"\n[[park.view]]\nx = 5000\ny = 3\n', encoding="utf-8")
    (data / "badopt.toml").write_text('name = "Bad Option"\n[views]\nroute = "zigzag"\n[[park]]\nfile = "parks/211010-'
                                      'rct2-alex-zarathustra-evergreen_gardens.park"\n', encoding="utf-8")
    fake = data / "fake-openrct2"
    fake.write_text('#!/bin/sh\n# convert SRC OUT: OUT gets a known park\nif [ "$1" = convert ]; then cp "%s" "$3"; '
                    'exit 0; fi\nexit 1\n' % src, encoding="utf-8")
    fake.chmod(fake.stat().st_mode | stat.S_IEXEC)
    newf = data / "newfolder"
    newf.mkdir(exist_ok=True)
    for z in ("250812-rct2-jaguar-ocean_breeze_floating_resort.zip", "160807-rct2-jaguar-littoral_ledges.zip"):
        shutil.copy2(data / "zips" / z, newf / z)
    shutil.copy2(src, newf / src.name)
    (newf / "Space Ünïcode name.park").write_bytes((data / "parks" / "180612-rct2-collabo-[h2h8_r5]_mandala.park").read_bytes())
    picks = sorted(str(p) for p in (data / "parks").glob("*.park"))[:4] + [str(data / "zips" / "251229-rct2-deanosrs-memories_of_mauritius.zip")]
    (data / "picks.txt").write_text("\n".join(picks) + "\n", encoding="utf-8")
    (data / "picks-bad.txt").write_text("\n".join(picks[:1] + [str(data / "parks" / "gone.park"), str(bad / "garbage.park")]) + "\n",
                                        encoding="utf-8")


def mk(label, *argv, tool="mksequence"):
    return (label, [tool, *argv])


CASES = [
    # builds
    mk("build", PL, "-o", "{W}/b1", "--route", "--animations"),
    mk("variants", PL, "-o", "{W}/b2", "--set", "circuit_variants=3", "--set", "circuit_reverse=true",
       "--set", "ride_pans=2", "--set", "pan='auto'"),
    mk("static-random", PL, "-o", "{W}/b3", "--set", "motion='static'", "--set", "route='random'"),
    mk("stock-layout", PL, "-o", "{W}/b3s", "--layout", "stock"),
    mk("window", PL, "-o", "{W}/b4", "--set", "screen=[1280, 720]", "--set", "window=[1280, 720]", "--set",
       "events=false", "--ignore-profiles"),
    mk("rides-only", PL, "-o", "{W}/b5", "--set", "only='rides'", "--set", "ride_pans=3"),
    mk("tuned", PL, "-o", "{W}/b6", "--set", "zoom_min=-1", "--set", "zoom_max=2", "--set", "count=12",
       "--set", "rotation='cycle'", "--set", "park_cap=60", "--set", "inertia=true", "--set", "districts=false"),
    mk("shuffle", "{D}/wide-shuffle.toml", "-o", "{W}/b7", "--seed", "7"),
    mk("cache-1", PL, "-o", "{W}/b8", "--cache", "{W}/cache", "--set", "route='picks'"),
    mk("cache-2", PL, "-o", "{W}/b8", "--cache", "{W}/cache", "--set", "route='picks'"),
    mk("spaces-out", PL, "-o", "{W}/out dir ü/seq", "--set", "count=4"),
    # installs and the game's tasks
    mk("install", PL, "-o", "{W}/i1", "--install", "--camera-log", *U),
    mk("install-built", "--install-built", "{W}/b1/Wide Check.result.json", *U),
    mk("live-build", "--live-build", "Wide Check", *U),
    mk("bakelive-list", "--list", "--user-dir", "{W}/user", tool="bakelive"),
    mk("bakelive", "--user-dir", "{W}/user", tool="bakelive"),
    mk("live-export", "--live-export", "Wide Check", "--to", "{W}/export.zip", *U),
    mk("live-copy", "--live-copy", "Wide Check", "--to", "{W}/copies/Wide copy.toml", *U),
    mk("live-add", "--live-add", "Wide Check", "--park", "{D}/zips/250812-rct2-jaguar-ocean_breeze_floating_resort.zip", *U),
    mk("live-add-list", "--live-add", "Wide Check", "--park-list", "{D}/picks.txt", *U),
    mk("live-add-new", "--live-add", "Wide Check", "--park", "{D}/zips/160807-rct2-jaguar-littoral_ledges.zip",
       "--openrct2", "{D}/fake-openrct2", *U),
    mk("live-add-sv6-noconv", "--live-add", "Wide Check", "--park", "{D}/zips/130621-rct2-dimi-[pt4_r5]_i_am_the_elephant_seal.zip", *U),
    mk("live-new", "--live-new", "{D}/newfolder", "--openrct2", "{D}/fake-openrct2", *U),
    mk("live-new-parks", "--live-new-parks", "{D}/picks.txt", "--to", "{W}/new/Picked.toml", *U),
    mk("gallery-details", "--gallery-details", "{D}/picks.txt", *U),
    mk("gallery-details-bad", "--gallery-details", "{D}/picks-bad.txt", *U),
    mk("live-import", "--live-import", "{W}/export.zip", "--user-dir", "{W}/user2", "--force"),
    # other tools
    mk("importparks", "{D}/zips", "-o", "{W}/lib", "--user-dir", "{W}/user3", "--name", "Imported",
       "--openrct2", "{D}/fake-openrct2", tool="importparks"),
    mk("importparks-again", "{D}/zips", "-o", "{W}/lib", "--user-dir", "{W}/user3", "--name", "Imported",
       "--openrct2", "{D}/fake-openrct2", tool="importparks"),
    mk("importparks-noconv", "{D}/zips", "-o", "{W}/lib2", "--user-dir", "{W}/user4", "--each", tool="importparks"),
    mk("bundle-export", "export", PL, "{W}/bundle.zip", "--parks", "--build", "{W}/b1", tool="bundle"),
    mk("bundle-import", "import", "{W}/bundle.zip", "--playlists", "{W}/bi/pl", "--profiles", "{W}/bi/prof",
       "--parks-to", "{W}/bi/parks", "--build-to", "{W}/bi/build", "--json", "{W}/bi/result.json", tool="bundle"),
    mk("parkinfo", "{D}/parks/180612-rct2-collabo-[h2h8_r5]_mandala.park",
       "{D}/zips/251229-rct2-deanosrs-memories_of_mauritius.zip", tool="parkinfo"),
    mk("districts", PL, "-o", "{W}/districts", tool="districts"),
    mk("ridesurvey", PL, "-o", "{W}/survey.txt", tool="ridesurvey"),
    mk("ridesurvey-zips", "{D}/zips", "{D}/parks", "--no-fill", "-o", "{W}/survey2.txt", tool="ridesurvey"),
    mk("viewstability", PL, "--runs", "2", "--park", "mandala", tool="viewstability"),
    mk("nedesigns", "{D}/zips/251229-rct2-deanosrs-memories_of_mauritius.zip", "230116-rct2-lurker-tin_train",
       "nothing-like-it", tool="nedesigns"),
    mk("tomlwrite", "--check", PL, "{D}/wide-shuffle.toml", tool="tomlwrite"),
    # failures: both should refuse alike
    mk("err-grid-circuit", "{D}/wide-grid.toml", "-o", "{W}/e1"),
    mk("err-bad-toml", "{D}/bad.toml", "-o", "{W}/e2"),
    mk("err-empty", "{D}/empty.toml", "-o", "{W}/e3"),
    mk("err-missing-park", "{D}/missing-park.toml", "-o", "{W}/e4"),
    mk("err-broken-park", "{D}/broken.toml", "-o", "{W}/e5"),
    mk("err-view-outside", "{D}/outside.toml", "-o", "{W}/e6"),
    mk("err-bad-route", "{D}/badopt.toml", "-o", "{W}/e7"),
    mk("err-bad-set", PL, "-o", "{W}/e8", "--set", "count=notatoml"),
    mk("err-no-playlist", "{D}/no-such.toml", "-o", "{W}/e9"),
    mk("err-live-unknown", "--live-build", "No Such Sequence", *U),
    mk("err-import-notzip", "--live-import", "{D}/wide.toml", "--user-dir", "{W}/user5", "--force"),
    mk("err-parkinfo-garbage", "{D}/broken/garbage.park", tool="parkinfo"),
    mk("err-parkinfo-cut", "{D}/broken/cut.park", tool="parkinfo"),
    mk("err-unzstd-garbage", "{D}/broken/garbage.park", "{W}/x.bin", tool="unzstd"),
    mk("err-bundle-notzip", "import", "{D}/wide.toml", "--playlists", "{W}/bx/pl", "--profiles", "{W}/bx/prof",
       "--parks-to", "{W}/bx/parks", tool="bundle"),
    mk("err-no-args"),
    mk("err-bakelive-nothing", "No Such", "--user-dir", "{W}/user6", tool="bakelive"),
]


def wanted(label, only):
    return not only or any(t in label for t in only.split(","))


def command(impl, argv):
    if impl == "python":
        return [sys.executable, str(ROOT / "tools" / (argv[0] + ".py"))] + argv[1:]
    return [impl] + argv


def main():
    import subprocess
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--rct", required=True)
    ap.add_argument("--data", required=True)
    ap.add_argument("--shipped", help="a data folder from tools/mkshipped.py; its screensaver/rct runs too")
    ap.add_argument("--work", default="/tmp/wide-work")
    ap.add_argument("--only", help="only cases whose label contains one of these texts (comma-separated)")
    args = ap.parse_args()
    data = Path(args.data).resolve()
    setup(data)
    base = Path(args.work).resolve()
    if base.exists():
        shutil.rmtree(base)
    impls = {"python": "python", "rct": os.path.abspath(args.rct)}
    if args.shipped:
        impls["shipped"] = str(Path(args.shipped).resolve() / "screensaver" / "rct")
    works = {k: base / k for k in impls}
    clean = {k: v for k, v in os.environ.items() if k not in ("RCT_SCREENSAVER_ROOT", "RCT_SCREENSAVER_HOME")}
    secs = {k: 0.0 for k in impls}
    diffs = []
    for w in works.values():
        for sub in ("user", "user2", "user3", "user4", "user5"):  # OpenRCT2 user folders exist before an install
            (w / sub).mkdir(parents=True)
        # Each its own copy of the playlists, as the game's tasks write to an installed playlist; parks shared
        mine = w / "data"
        mine.mkdir()
        for item in data.iterdir():
            if item.suffix in (".toml", ".txt"):
                text = item.read_text(encoding="utf-8")
                (mine / item.name).write_text(text.replace(str(data), str(mine)), encoding="utf-8")
            else:
                (mine / item.name).symlink_to(item)
    for label, argv in CASES:
        if not wanted(label, args.only):
            continue
        res = {}
        for impl, prog in impls.items():
            w = works[impl]
            filled = [a.replace("{D}", str(w / "data")).replace("{W}", str(w)) for a in argv]
            env = dict(clean, RCT_SCREENSAVER_HOME=str(w / "home"), HOME=str(w / "home"))
            if impl == "rct":
                env["RCT_SCREENSAVER_ROOT"] = str(ROOT)
            t = time.time()
            try:
                r = subprocess.run(command(prog, filled), capture_output=True, text=True, encoding="utf-8",
                                   errors="replace", env=env, cwd=str(w), timeout=1800)
                code, out, err = r.returncode, r.stdout, r.stderr
            except subprocess.TimeoutExpired:
                code, out, err = -9, "", "timeout"
            secs[impl] += time.time() - t
            res[impl] = (code, normal(out, w), normal(err, w).strip().splitlines()[-1:])
        py = res["python"]
        line = []
        for impl in impls:
            if impl == "python":
                continue
            r = res[impl]
            same_code = (py[0] == 0) == (r[0] == 0) and (py[0] == 0 or py[0] == r[0] or label.startswith("err-"))
            if not same_code:
                diffs.append("%s [%s]: exit %d (Python) vs %d: %s / %s" % (label, impl, py[0], r[0], py[2], r[2]))
            elif py[1] != r[1]:
                a, b = py[1].splitlines(), r[1].splitlines()
                i = next((i for i in range(max(len(a), len(b))) if a[i:i + 1] != b[i:i + 1]), 0)
                diffs.append("%s [%s]: output line %d: %r vs %r" % (label, impl, i + 1, a[i:i + 1], b[i:i + 1]))
            line.append("%s %s" % (impl, "same" if same_code and py[1] == r[1] else "DIFFERENT"))
        print("%-22s exit %s  %s" % (label, "/".join(str(res[i][0]) for i in impls), ", ".join(line)), flush=True)
        if label.startswith("err-") or py[0]:
            for impl in impls:
                print("    %-8s %s" % (impl, (res[impl][2] or [""])[0][:200]))
    trees = {k: tree(w) for k, w in works.items()}
    for impl in impls:
        if impl == "python":
            continue
        a, b = trees["python"], trees[impl]
        for rel in sorted(set(a) | set(b)):
            if rel.startswith(("home/", "data/")) and not rel.endswith(".toml") or rel in DROP:
                continue
            if rel not in b:
                diffs.append("[%s] file only from Python: %s" % (impl, rel))
            elif rel not in a:
                diffs.append("[%s] file only from %s: %s" % (impl, impl, rel))
            elif comparable(rel, a[rel].read_bytes(), works["python"]) != comparable(rel, b[rel].read_bytes(), works[impl]):
                diffs.append("[%s] file differs: %s" % (impl, rel))
    for d in diffs:
        print("  " + d)
    print("SUMMARY cases=%d differences=%d %s" % (
        sum(1 for c in CASES if wanted(c[0], args.only)), len(diffs),
        " ".join("%s=%.1fs" % kv for kv in secs.items())))
    return 1 if diffs else 0


if __name__ == "__main__":
    sys.exit(main())
