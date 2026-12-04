#!/usr/bin/env python3
"""Runs a driver over a suite's cases and compares each answer with the oracle's cached answer.

    python3 rewrite/check/run.py --suite zstd|park --driver "<command>" [--only P1,P2] [--data DIR]
                                 [--log FILE] [--note TEXT] [--timeout S]
    python3 rewrite/check/run.py --suite zstd|park --fill [--refresh] [--only ...]   # ask the oracle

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


def judge(exp, got):
    if isinstance(got, str):
        return [got]
    diffs = []
    for k in ("ok", "found"):
        if exp.get(k) != got.get(k):
            diffs.append(f"{k}: expected {short(exp.get(k))}, got {short(got.get(k))}")
    if diffs or not (exp.get("ok") and exp.get("found")):
        return diffs
    compare({k: v for k, v in exp.items() if k not in ("ok", "found")}, got, "", diffs)
    return diffs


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
            f, digest = cache_file(cid), sha_file(req["path"])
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
        if entry["input_sha256"] != sha_file(req["path"]):
            print(f"FAIL {cid}: input changed since the answer was cached (run with --fill)")
            failed += 1
            continue
        diffs = judge(entry["answer"], driver.ask(req))
        if diffs:
            failed += 1
            print(f"FAIL {cid}: " + "; ".join(diffs[:5]) + (f"; ... {len(diffs) - 5} more" if len(diffs) > 5 else ""))
        else:
            passed += 1
    driver.stop()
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
