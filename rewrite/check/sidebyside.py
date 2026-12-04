#!/usr/bin/env python3
"""The Python tools and `rct` side by side on this machine: the same commands, each in a work folder of its
own, then every file and output compared. Made for Windows, where the call suites cannot run (they record and
replay on Linux paths), but runs anywhere.

    python rewrite/check/sidebyside.py --rct PATH [--work DIR] [--playlist TOML] [--zips DIR] [--keep]

Steps, each run by both: a build of the playlist with routes and animations, the same with variants, an
install into an empty user folder, a live build from that folder, a bake of its live file, and (with --zips)
the importer on a folder of downloads. Text files are compared with line endings and the work folder's path
written alike (as is, with forward slashes and JSON-escaped), JSON as data (key order aside); generator.json's
python/script, the clock's keys in JSON and time stamps in names are left out. Prints one line per difference and a SUMMARY line; exit status 1 on any difference.
"""
import argparse, json, os, re, shutil, subprocess, sys, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
STAMP = re.compile(r"\d{8}-\d{6}")


def steps(playlist, zips):
    out = [
        ("build", ["mksequence", playlist, "-o", "{W}/out", "--route", "--animations"]),
        ("variants", ["mksequence", playlist, "-o", "{W}/out2", "--set", "circuit_variants=3", "--set",
                      "circuit_reverse=true", "--set", "pan='auto'"]),
        ("install", ["mksequence", playlist, "-o", "{W}/out3", "--install", "--user-dir", "{W}/user", "--force"]),
        ("live-build", ["mksequence", "--live-build", "{NAME}", "--user-dir", "{W}/user", "--force"]),
        ("bakelive", ["bakelive", "{NAME}", "--user-dir", "{W}/user"]),
    ]
    if zips:
        out.append(("importparks", ["importparks", zips, "-o", "{W}/lib", "--user-dir", "{W}/user", "--name", "Side"]))
    return out


def playlist_name(path):
    import tomllib
    with open(path, "rb") as f:
        return tomllib.load(f).get("name") or Path(path).stem


def run(impl, argv, env):
    if impl == "python":
        cmd = [sys.executable, str(ROOT / "tools" / (argv[0] + ".py"))] + argv[1:]
    else:
        cmd = [impl] + argv
    start = time.time()
    r = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace", env=env,
                       cwd=str(ROOT), creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    return r.returncode, r.stdout, r.stderr, time.time() - start


def normal(text, work):
    for form in (str(work), str(work).replace("\\", "/"), json.dumps(str(work))[1:-1]):
        text = text.replace(form, "{W}")
    text = text.replace("\r\n", "\n").replace("\\\\", "/").replace("\\", "/")
    return STAMP.sub("STAMP", text)


def tree(work):
    files = {}
    for path in sorted(work.rglob("*")):
        if path.is_file():
            rel = STAMP.sub("STAMP", path.relative_to(work).as_posix())
            if rel.endswith(".pkl") or "park-cache/code" in rel:
                continue
            files[rel] = path
    return files


TIME_KEYS = {"written", "saved", "at", "built", "installed", "created", "started", "finished", "time", "mtime", "modified"}


def scrub(value):
    """JSON with the clock's keys left out (each run has its own times)."""
    if isinstance(value, dict):
        return {k: scrub(v) for k, v in value.items() if k not in TIME_KEYS}
    if isinstance(value, list):
        return [scrub(v) for v in value]
    return value


def comparable(rel, data, work):
    """A file as compared: JSON as data (key order and times aside), other text with paths and line ends
    alike, anything else as bytes."""
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        return data
    text = normal(text, work)
    if rel.endswith(".json"):
        try:
            obj = scrub(json.loads(text))
        except ValueError:
            return text
        if rel.endswith("generator.json") and isinstance(obj, dict):
            obj.pop("python", None), obj.pop("script", None)
        return json.dumps(obj, sort_keys=True)
    return text


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--rct", required=True, help="the rct program to compare with the Python")
    ap.add_argument("--work", default=str(ROOT / "build" / "sidebyside"))
    ap.add_argument("--playlist", default=str(ROOT / "playlists" / "example.toml"))
    ap.add_argument("--zips", help="a folder of park downloads for the importer step")
    ap.add_argument("--keep", action="store_true", help="keep an earlier run's work folders")
    args = ap.parse_args()
    base = Path(args.work).resolve()
    if base.exists() and not args.keep:
        shutil.rmtree(base)
    impls = {"python": base / "py", "rct": base / "rct"}
    name = playlist_name(args.playlist)
    env = {k: v for k, v in os.environ.items() if k not in ("RCT_SCREENSAVER_ROOT", "RCT_SCREENSAVER_HOME")}
    diffs, seconds = [], {"python": 0.0, "rct": 0.0}
    for impl, work in impls.items():
        (work / "user").mkdir(parents=True, exist_ok=True)
    for label, argv in steps(os.path.abspath(args.playlist), args.zips):
        results = {}
        for impl, work in impls.items():
            filled = [a.replace("{W}", str(work)).replace("{NAME}", name) for a in argv]
            env_impl = dict(env, RCT_SCREENSAVER_HOME=str(work / "home"))
            if impl == "rct":  # its data from this checkout, as the Python's, wherever the program sits
                env_impl["RCT_SCREENSAVER_ROOT"] = str(ROOT)
            code, out, err, took = run("python" if impl == "python" else os.path.abspath(args.rct), filled, env_impl)
            seconds[impl] += took
            results[impl] = (code, normal(out, work), normal(err, work).strip().splitlines()[-1:] if code else [])
        (pc, po, pe), (rc, ro, re_) = results["python"], results["rct"]
        status = "same" if (pc, po) == (rc, ro) else "DIFFERENT"
        print("%-12s exit %d/%d  output %s" % (label, pc, rc, status))
        if pc != rc:
            diffs.append("%s: exit %d (Python) vs %d (rct): %s / %s" % (label, pc, rc, pe, re_))
        elif po != ro:
            a, b = po.splitlines(), ro.splitlines()
            first = next((i for i in range(max(len(a), len(b))) if (a[i:i + 1] != b[i:i + 1])), 0)
            diffs.append("%s: output line %d: %r vs %r" % (label, first + 1, a[first:first + 1], b[first:first + 1]))
    py, rs = tree(impls["python"]), tree(impls["rct"])
    for rel in sorted(set(py) | set(rs)):
        if rel not in rs:
            diffs.append("file only from Python: " + rel)
        elif rel not in py:
            diffs.append("file only from rct: " + rel)
        elif comparable(rel, py[rel].read_bytes(), impls["python"]) != comparable(rel, rs[rel].read_bytes(), impls["rct"]):
            diffs.append("file differs: " + rel)
    for d in diffs:
        print("  " + d)
    print("SUMMARY files=%d differences=%d python=%.1fs rct=%.1fs" % (len(set(py) | set(rs)), len(diffs),
                                                                      seconds["python"], seconds["rct"]))
    return 1 if diffs else 0


if __name__ == "__main__":
    sys.exit(main())
