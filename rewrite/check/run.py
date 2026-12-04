#!/usr/bin/env python3
"""Runs a driver over a suite's cases and compares each answer with the oracle's cached answer.

    python3 rewrite/check/run.py --suite zstd|park|spots --driver "<command>" [--only P1,P2] [--data DIR]
                                 [--log FILE] [--note TEXT] [--timeout S]
    python3 rewrite/check/run.py --suite zstd|park|spots --fill [--refresh] [--only ...]   # ask the oracle

The driver speaks rewrite/check/protocol.md. Expected answers live in <data>/cache/<suite>/, keyed by
case id and the SHA-256 of the case's input, outside the repository; --fill asks the oracle
(rewrite/check/oracle.py) for every case not cached or whose input changed (--refresh: all).
Cases listed in <data>/cache/<suite>/excluded.json are skipped (see the check's README).
--only keeps cases whose id starts with one of the comma-separated prefixes.
--log appends one tab-separated row per run: time_utc, suite, cases, passed, failed, note.
The last line printed is always: SUMMARY suite=<s> cases=<n> passed=<p> failed=<f> seconds=<t>
Exit status: 0 all equal, 1 a difference, 2 the driver did not start or speak the protocol.
"""
import datetime, hashlib, json, shlex, subprocess, sys, threading, time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import ROOT, cases, data_dir  # noqa: E402

ORACLE = [sys.executable, str(ROOT / "rewrite/check/oracle.py")]


def arg(argv, name, default=None):
    return argv[argv.index(name) + 1] if name in argv else default


class Driver:
    def __init__(self, cmd, timeout):
        self.cmd, self.timeout, self.p = cmd, timeout, None

    def start(self):
        self.p = subprocess.Popen(self.cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, text=True, encoding="utf-8", bufsize=1)
        hello = self.ask({"op": "hello"})
        if not isinstance(hello, dict) or hello.get("protocol") != 1:
            raise RuntimeError(f"driver did not answer hello with protocol 1: {hello!r}")

    def ask(self, req):
        """The answer as a dict, or a string saying why there is none."""
        if self.p is None or self.p.poll() is not None:
            return "driver not running"
        box = []

        def read():
            try:
                self.p.stdin.write(json.dumps(req) + "\n")
                self.p.stdin.flush()
                box.append(self.p.stdout.readline())
            except (OSError, ValueError) as e:
                box.append(e)
        t = threading.Thread(target=read, daemon=True)
        t.start()
        t.join(self.timeout)
        if t.is_alive():
            self.restart()
            return f"no answer within {self.timeout} s (driver restarted)"
        line = box[0] if box else ""
        if isinstance(line, Exception) or not line:
            self.restart()
            return f"driver exited or closed its output ({line!r}) (restarted)"
        try:
            return json.loads(line)
        except ValueError:
            return f"answer is not JSON: {line[:200]!r}"

    def restart(self):
        self.stop()
        try:
            self.start()
        except Exception:
            self.p = None

    def stop(self):
        if self.p:
            self.p.kill()
            self.p.wait()
            self.p = None


def input_digest(req):
    """The case's input: the file's SHA-256, and the options where the request carries them."""
    d = sha_file(req["path"])
    if "options" in req:
        d += ":" + hashlib.sha256(json.dumps(req["options"], sort_keys=True).encode()).hexdigest()[:16]
    return d


def sha_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def same_value(e, g):
    if isinstance(e, bool) or isinstance(g, bool):
        return type(e) is type(g) and e == g
    if isinstance(e, (int, float)) and isinstance(g, (int, float)):
        return e == g
    return type(e) is type(g) and e == g


def short(v):
    s = json.dumps(v, ensure_ascii=False)
    return s if len(s) <= 120 else s[:117] + "..."


def compare(exp, got, path, out):
    """Appends 'path: expected X, got Y' lines for every difference (protocol.md "Comparison")."""
    if isinstance(exp, dict) and isinstance(got, dict):
        for k in exp:
            if k == "error":
                continue
            if k not in got:
                out.append(f"{path}.{k}: missing (expected {short(exp[k])})")
            else:
                compare(exp[k], got[k], f"{path}.{k}", out)
    elif isinstance(exp, list) and isinstance(got, list):
        if len(exp) != len(got):
            out.append(f"{path}: expected {len(exp)} items, got {len(got)}")
        for i, (a, b) in enumerate(zip(exp, got)):
            compare(a, b, f"{path}[{i}]", out)
    elif isinstance(exp, str) and exp.startswith("parse error") and isinstance(got, str):
        if not got.startswith("parse error"):
            out.append(f"{path}: expected a string starting 'parse error', got {short(got)}")
    elif not same_value(exp, got):
        out.append(f"{path}: expected {short(exp)}, got {short(got)}")


def judge(exp, got, req=None):
    if isinstance(got, str):
        return [got]
    diffs = []
    for k in ("ok", "found"):
        if exp.get(k) != got.get(k):
            diffs.append(f"{k}: expected {short(exp.get(k))}, got {short(got.get(k))}")
    if diffs or not (exp.get("ok") and exp.get("found")):
        return diffs
    if req and req.get("op") == "spots":
        return judge_spots(exp, got, req)
    compare({k: v for k, v in exp.items() if k not in ("ok", "found")}, got, "", diffs)
    return diffs


# Suite `spots` (protocol.md "Suite spots"): floats within a relative tolerance, candidates matched by
# their spot, and a different pick passing when it was a near-tie (owner, 2026-12-04).
FORGIVEN = {"borderline": 0, "near-tie": 0}  # how often the spots judge used its leeway
TOL = 0.01      # relative, for scores, fills and shares
COORD = 0.01    # tiles, for spot and aim x, y (world units / 100 for z)


def close(e, g, tol=TOL):
    if e is None or g is None:
        return e is g
    return abs(e - g) <= max(tol * max(abs(e), abs(g)), 1e-9)


def near_point(a, b):
    return (abs(a[0] - b[0]) <= COORD and abs(a[1] - b[1]) <= COORD and abs(a[2] - b[2]) <= COORD * 100)


def borderline(c, opts):
    """A candidate on one side only is forgiven when it sits at a threshold: its spot score at
    min_score, or its frame fill at fill_min, within the tolerance."""
    return close(c["spotScore"], float(opts["min_score"])) or (
        float(opts["fill_min"]) and close(c["fill"], float(opts["fill_min"])))


def judge_spots(exp, got, req):
    out, opts = [], req["options"]
    for k in ("bounds", "overview"):
        if exp[k] is None or got.get(k) is None:
            if exp[k] is not got.get(k):
                out.append(f"{k}: expected {short(exp[k])}, got {short(got.get(k))}")
            continue
        for m, v in exp[k].items():
            g = got[k].get(m) if isinstance(got[k], dict) else None
            ok = (isinstance(g, (int, float)) and not isinstance(g, bool)
                  and (abs(v - g) <= 0.011 if m in ("cx", "cy") else abs(v - g) <= 1 if m in ("x", "y", "z", "zm") else v == g))
            if not ok:
                out.append(f"{k}.{m}: expected {short(v)}, got {short(g)}")
    if exp.get("bounds") is None:
        return out
    for k in ("size", "detailed"):
        if exp[k] != got.get(k):
            out.append(f"{k}: expected {exp[k]}, got {short(got.get(k))}")
    levels = got.get("levels")
    if not isinstance(levels, dict):
        return out + ["levels: missing"]
    for zoom in sorted(set(exp["levels"]) | set(levels), key=int):
        e_list, g_list = exp["levels"].get(zoom, []), list(levels.get(zoom, []))
        unmatched = []
        for c in e_list:
            best = None
            for i, d in enumerate(g_list):
                if (d.get("cell") == c["cell"] and d.get("rotation") == c["rotation"]
                        and isinstance(d.get("spot"), list) and len(d["spot"]) == 3 and near_point(c["spot"], d["spot"])):
                    best = i
                    break
            if best is None:
                if borderline(c, opts):
                    FORGIVEN["borderline"] += 1
                else:
                    unmatched.append(c)
                continue
            d = g_list.pop(best)
            bad = [m for m in ("score", "spotScore", "seen", "active", "fill") if not close(c[m], d.get(m))]
            if not (isinstance(d.get("aim"), list) and len(d["aim"]) == 3 and near_point(c["aim"], d["aim"])):
                bad.append("aim")
            if bad:
                out.append(f"levels[{zoom}] spot {short([round(v, 2) for v in c['spot']])} cell {c['cell']} rotation "
                           f"{c['rotation']}: " + ", ".join(f"{m} expected {short(c[m])} got {short(d.get(m))}" for m in bad))
        for c in unmatched:
            out.append(f"levels[{zoom}]: missing candidate {short(c)}")
        for d in g_list:
            if isinstance(d, dict) and "spotScore" in d and "fill" in d and borderline(d, opts):
                FORGIVEN["borderline"] += 1
            else:
                out.append(f"levels[{zoom}]: unexpected candidate {short(d)}")
    picks = got.get("picks")
    if not isinstance(picks, list):
        return out + ["picks: missing"]
    e_picks = exp["picks"]
    for i, e in enumerate(e_picks):
        if i >= len(picks):
            out.append(f"picks: expected {len(e_picks)}, got {len(picks)}")
            break
        g = picks[i]
        same = (isinstance(g, dict) and g.get("zoom") == e["zoom"] and g.get("cell") == e["cell"]
                and g.get("rotation") == e["rotation"] and isinstance(g.get("spot"), list) and len(g["spot"]) == 3
                and near_point(e["spot"], g["spot"]))
        if not same:
            # A different pick passes when the expected pick led its runner-up by no more than the
            # tolerance and the two winners rank within it; the picks after it are not compared.
            if not (e["lead"] is not None and e["lead"] <= 1 + TOL and isinstance(g, dict) and close(e["rank"], g.get("rank"))):
                out.append(f"picks[{i}]: expected {short(e)}, got {short(g)}")
            else:
                FORGIVEN["near-tie"] += 1
            return out
        bad = [m for m in ("rank", "holdScore") if not close(e[m], g.get(m))]
        if e["lead"] is not None and not close(e["lead"], g.get("lead")):
            bad.append("lead")
        bad += [m for m in ("x", "y", "z") if not (isinstance(g.get(m), (int, float)) and abs(e[m] - g[m]) <= 1)]
        if bad:
            out.append(f"picks[{i}]: " + ", ".join(f"{m} expected {short(e[m])} got {short(g.get(m))}" for m in bad))
    if len(picks) > len(e_picks):
        out.append(f"picks: expected {len(e_picks)}, got {len(picks)}")
    return out


def main(argv):
    suite = arg(argv, "--suite")
    if not suite or not ({"--driver", "--fill"} & set(argv)):
        print(__doc__)
        return 2
    data = data_dir(argv)
    cache = data / "cache" / suite
    cache.mkdir(parents=True, exist_ok=True)
    excluded = json.loads((cache / "excluded.json").read_text()) if (cache / "excluded.json").exists() else {}
    prefixes = [p for p in (arg(argv, "--only") or "").split(",") if p]
    todo = [(cid, req) for cid, req in cases(data, suite)
            if (not prefixes or any(cid.startswith(p) for p in prefixes)) and cid not in excluded]
    timeout = float(arg(argv, "--timeout", 180))
    t0 = time.time()

    def cache_file(cid):
        return cache / (cid.replace("/", "__") + ".json")

    if "--fill" in argv:
        oracle = Driver(ORACLE, timeout)
        oracle.start()
        asked = 0
        for cid, req in todo:
            f, digest = cache_file(cid), input_digest(req)
            if f.exists() and "--refresh" not in argv and json.loads(f.read_text())["input_sha256"] == digest:
                continue
            ans = oracle.ask(req)
            if isinstance(ans, str):
                print(f"{cid}: oracle gave no answer: {ans}")
                continue
            f.write_text(json.dumps({"input_sha256": digest, "answer": ans}, ensure_ascii=False))
            asked += 1
        oracle.stop()
        print(f"SUMMARY suite={suite} filled={asked} cases={len(todo)} seconds={time.time() - t0:.1f}")
        return 0

    driver = Driver(shlex.split(arg(argv, "--driver")), timeout)
    try:
        driver.start()
    except Exception as e:
        print(f"driver failed to start: {e}")
        print(f"SUMMARY suite={suite} cases={len(todo)} passed=0 failed={len(todo)} seconds={time.time() - t0:.1f}")
        return 2
    passed = failed = 0
    for cid, req in todo:
        f = cache_file(cid)
        if not f.exists():
            print(f"FAIL {cid}: no cached answer (run with --fill)")
            failed += 1
            continue
        entry = json.loads(f.read_text())
        if entry["input_sha256"] != input_digest(req):
            print(f"FAIL {cid}: input changed since the answer was cached (run with --fill)")
            failed += 1
            continue
        diffs = judge(entry["answer"], driver.ask(req), req)
        if diffs:
            failed += 1
            print(f"FAIL {cid}: " + "; ".join(diffs[:5]) + (f"; ... {len(diffs) - 5} more" if len(diffs) > 5 else ""))
        else:
            passed += 1
    driver.stop()
    if suite == "spots":
        print(f"spots leeway used: {FORGIVEN['borderline']} borderline candidates, {FORGIVEN['near-tie']} near-tie picks")
    secs = time.time() - t0
    if arg(argv, "--log"):
        log = Path(arg(argv, "--log"))
        new = not log.exists()
        with open(log, "a", encoding="utf-8") as fh:
            if new:
                fh.write("time_utc\tsuite\tcases\tpassed\tfailed\tnote\n")
            now = datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds")
            fh.write(f"{now}\t{suite}\t{len(todo)}\t{passed}\t{failed}\t{arg(argv, '--note', '')}\n")
    print(f"SUMMARY suite={suite} cases={len(todo)} passed={passed} failed={failed} seconds={secs:.1f}")
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
