#!/usr/bin/env python3
"""Records a call suite: runs the suite's scenarios on the Python with its target functions wrapped, and its
command-line cases, and writes the cases (visible) and the Python's answers (hidden).

    python3 rewrite/check/record.py --suite NAME [--data DIR] [--max N]

A suite is rewrite/check/suites/NAME.py (protocol.md "Call suites"). It defines
- TARGETS: functions as "module.function" (tools/<module>.py). Each call the scenarios make is a case
  (a call made from inside another call of the same function is not); identical calls count once; at most
  MAX_PER_FN (default 60) per function, the first ones.
- FS (optional): targets that read or write files. Their cases carry the scratch folder's files before the
  call, and the answer the files after it.
- scenarios(rec) (optional): runs Python code that makes the calls. rec.root is the scratch folder (temp files
  go there; HOME and XDG_CONFIG_HOME point into it), rec.data the data folder, rec.unittests(names) runs
  tools/tests modules, rec.refs(mapping) names large values (id -> name) that cases carry as {"__ref__": name}.
- CLI (optional): command-line cases, each {"id", "tool", "argv", "files"?, "env"?, "stdin"?, "compare"?, "setup"?}.
  setup: steps ({"tool", "argv", "may_fail"?}, or {"write": {path: text}}) run on the Python before recording; the files they leave become the
  case's files (so a port is judged on the last command alone). pre: steps run by the implementation under test
  (the Python when recording, the port when judged) before the command, not compared.
- MAX_PER_FN, MAX_CASE_BYTES (larger calls are not recorded), MAX_PER_BUCKET (with rec.bucket set by the scenarios), judge(case, exp, got) (optional).

Writes <data>/calls/<suite>/cases.jsonl and blobs/ (inputs: workers may read them), and
<data>/cache/<suite>/expected.jsonl and blobs/ (answers: hidden from workers).
"""
import contextlib, fnmatch, functools, hashlib, importlib, importlib.util, inspect, io, json, os, shutil, subprocess, sys
import tempfile, unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from common import ROOT, data_dir  # noqa: E402
import tagged  # noqa: E402

ENV_KEYS = ("HOME", "XDG_CONFIG_HOME", "RCT_SCREENSAVER_HOME")
SKIP_DIRS = {"__pycache__"}


def load_suite(name):
    spec = importlib.util.spec_from_file_location(f"suite_{name}", HERE / "suites" / f"{name}.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    DROP[:] = getattr(mod, "DROP_FILES", [])
    SUBS[:] = [(__import__("re").compile(a), b) for a, b in getattr(mod, "SUBS", [])]
    return mod


def put_blob(folder, b):
    h = hashlib.sha256(b).hexdigest()
    p = folder / h[:2] / h
    if not p.exists():
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(b)
    return h


BIG_FILE = 1 << 20
SUBS = []  # a suite's SUBS: (regex, replacement) applied to file paths, text files and standard output (time stamps)
DROP = []  # a suite's DROP_FILES: globs of files neither restored nor compared (an implementation's own cache)


def snapshot(root, blobs, limit=64 << 20, big=BIG_FILE):
    """{relative path: sha256 of its bytes, or null for an empty folder}, blobs stored. Files over BIG_FILE
    (park copies) are left out: neither restored for a case nor compared after it. In a text file, the folder's
own path is written $ROOT."""
    out, total = {}, 0
    root = Path(root)
    rootstr = str(root)
    if not root.exists():
        return out
    for dirpath, dirs, files in os.walk(root):
        dirs[:] = sorted(d for d in dirs if d not in SKIP_DIRS)
        rel = Path(dirpath).relative_to(root).as_posix()
        if not files and not dirs and rel != ".":
            out[subs(rel) + "/"] = None
        for f in sorted(files):
            p = Path(dirpath) / f
            if p.is_symlink() or p.stat().st_size > big:
                continue
            relf = (Path(rel) / f).as_posix() if rel != "." else f
            if DROP and any(fnmatch.fnmatch(relf, g) for g in DROP):
                continue
            key = subs(relf)
            b = p.read_bytes()
            if rootstr.encode() in b or SUBS:
                try:
                    b = subs(b.decode("utf-8").replace(rootstr, "$ROOT")).encode("utf-8")
                except UnicodeDecodeError:
                    pass
            total += len(b)
            if total > limit:
                raise tagged.Unencodable("scratch folder too large")
            out[key] = put_blob(blobs, b)
    return out


def subs(text):
    for rx, rep in SUBS:
        text = rx.sub(rep, text)
    return text


def subst(v, a, b):
    """Every string in a JSON value with a replaced by b."""
    if isinstance(v, str):
        return v.replace(a, b)
    if isinstance(v, list):
        return [subst(x, a, b) for x in v]
    if isinstance(v, dict):
        return {subst(k, a, b): subst(x, a, b) for k, x in v.items()}
    return v


class Recorder:
    def __init__(self, suite, data, max_per_fn):
        self.suite, self.data = suite, data
        self.max = max_per_fn
        # (as deep as a replay's scratch folder, calls.py's <tmp>/calls-*/w<n>/root: relative paths out of it agree)
        self.root = Path(tempfile.mkdtemp(prefix="rec-")).resolve() / "w" / "root"
        self.root.mkdir(parents=True)
        self.calls_dir = data / "calls" / suite.__name__[6:]
        self.cache_dir = data / "cache" / suite.__name__[6:]
        for d in (self.calls_dir, self.cache_dir):
            shutil.rmtree(d, ignore_errors=True)
            (d / "blobs").mkdir(parents=True)
        self.cases, self.answers, self.seen, self.per_fn = [], [], set(), {}
        self.mocked = 0
        self.wrapped = []
        self.guard_mocks()
        # Suites may spread cases out: at most bucket_max per function and bucket (rec.bucket, set by the scenario)
        self.bucket, self.per_bucket = None, {}
        self.bucket_max = getattr(suite, "MAX_PER_BUCKET", 10 ** 9)
        self.max_case_bytes = getattr(suite, "MAX_CASE_BYTES", 1 << 30)
        self.active = set()
        self._refs = {}
        self.context = {}  # how to rebuild the values passed by reference (a suite's hooks fill it in)
        self.fs = set(getattr(suite, "FS", ()))

    def guard_mocks(self):
        """Counts unittest.mock patches in force (and plain reassignments of a target, checked at the call)."""
        from unittest import mock
        rec, P = self, mock._patch
        enter, exit_ = P.__enter__, P.__exit__

        def __enter__(p):
            rec.mocked += 1
            return enter(p)

        def __exit__(p, *a):
            rec.mocked -= 1
            return exit_(p, *a)
        P.__enter__, P.__exit__ = __enter__, __exit__
        P.start, P.stop = __enter__, lambda p: __exit__(p, None, None, None)

    def in_blob(self, b):
        h = put_blob(self.calls_dir / "blobs", b)
        return str(self.calls_dir / "blobs" / h[:2] / h)

    def refs(self, mapping):
        self._refs = dict(mapping)

    def norm(self, v):
        return subst(v, str(self.root), "$ROOT")

    def env(self):
        return {k: self.norm(os.environ[k]) for k in ENV_KEYS if k in os.environ}

    def wrap(self, target):
        modname, fname = target.split(".", 1)
        mod = importlib.import_module(modname)
        orig = getattr(mod, fname)
        sig = inspect.signature(orig)
        rec = self

        @functools.wraps(orig)
        def wrapper(*a, **kw):
            if target in rec.active or rec.per_fn.get(target, 0) >= rec.max or \
                    rec.per_bucket.get((target, rec.bucket), 0) >= rec.bucket_max:
                return orig(*a, **kw)
            try:
                bound = sig.bind(*a, **kw)
                bound.apply_defaults()
                params = list(bound.arguments)
                values = list(bound.arguments.values())
                args_in = rec.norm(tagged.encode(values, rec._refs, blobs=rec.in_blob))
                files_in = snapshot(rec.root, rec.calls_dir / "blobs") if target in rec.fs else None
            except (tagged.Unencodable, TypeError, ValueError, RecursionError):
                return orig(*a, **kw)
            text = json.dumps([target, args_in, rec.env(), files_in], sort_keys=True)
            if len(text) > rec.max_case_bytes:
                return orig(*a, **kw)
            key = hashlib.sha256(text.encode()).hexdigest()
            rec.active.add(target)
            outer, buf = sys.stdout, io.StringIO()
            sys.stdout = buf
            try:
                result = orig(*a, **kw)
            except Exception as e:
                rec.active.discard(target)
                sys.stdout = outer
                outer.write(buf.getvalue())
                rec.store(target, key, params, args_in, files_in, {"raised": type(e).__name__})
                raise
            sys.stdout = outer
            outer.write(buf.getvalue())
            rec.active.discard(target)
            try:
                ans = {"result": rec.norm(tagged.encode(result, rec._refs))}
                if buf.getvalue():
                    ans["stdout"] = rec.norm(buf.getvalue())
                after = rec.norm(tagged.encode(list(bound.arguments.values()), rec._refs, blobs=rec.in_blob))
                changed = {str(i): x for i, (x, y) in enumerate(zip(after, args_in)) if x != y}
                if changed:
                    ans["argsAfter"] = changed
                if target in rec.fs:
                    ans["files"] = snapshot(rec.root, rec.cache_dir / "blobs")
            except (tagged.Unencodable, RecursionError):
                return result
            rec.store(target, key, params, args_in, files_in, ans)
            return result

        setattr(mod, fname, wrapper)
        self.wrapped.append((mod, fname, wrapper))
        for k, v in list(vars(mod).items()):  # tables of functions ({"Animator": (key, animator_spots)})
            if isinstance(v, dict):
                for dk, dv in list(v.items()):
                    if dv is orig:
                        v[dk] = wrapper
                    elif isinstance(dv, tuple) and any(x is orig for x in dv):
                        v[dk] = tuple(wrapper if x is orig else x for x in dv)
        for m in list(sys.modules.values()):  # `from module import function` copies
            try:
                if m is not mod and getattr(m, fname, None) is orig:
                    setattr(m, fname, wrapper)
            except Exception:
                pass

    def store(self, target, key, params, args, files, ans):
        if key in self.seen or self.mocked or any(getattr(m, f) is not w for m, f, w in self.wrapped):
            return  # (a call made while a test has mocked something can't be replayed: its callees were fakes)
        self.seen.add(key)
        n = self.per_fn.get(target, 0)
        self.per_fn[target] = n + 1
        self.per_bucket[(target, self.bucket)] = self.per_bucket.get((target, self.bucket), 0) + 1
        cid = f"{target}/{n:03d}"
        case = {"id": cid, "fn": target, "params": params, "args": args, "env": self.env()}
        if '"__ref__"' in json.dumps(args):
            case["refs"] = json.loads(json.dumps(self.context))
        if files is not None:
            case["files"] = files
        self.cases.append(case)
        self.answers.append(dict(ans, id=cid))

    def unittests(self, names):
        old = os.getcwd()
        os.chdir(ROOT / "tools")
        try:
            loader = unittest.defaultTestLoader
            suite = loader.discover(str(ROOT / "tools" / "tests"), top_level_dir=str(ROOT / "tools" / "tests")) \
                if not names else loader.loadTestsFromNames(names)
            r = unittest.TextTestRunner(stream=io.StringIO(), verbosity=0).run(suite)
            print(f"  unittests: {r.testsRun} run, {len(r.failures)} failures, {len(r.errors)} errors", file=sys.stderr)
        finally:
            os.chdir(old)

    def run_cli(self, case):
        """Runs one command-line case on the Python; returns the answer."""
        work = Path(tempfile.mkdtemp(prefix="cli-")).resolve() / "w"
        try:
            req = prepare_cli(case, work, self.data, self.calls_dir / "blobs")
            if case.get("setup"):
                # Steps run on the Python first; the folder they leave becomes the case's files.
                for step in case.pop("setup"):
                    if "write" in step:  # {"write": {rel: text}}: files written between steps
                        for rel, text in step["write"].items():
                            (work / "root" / rel).parent.mkdir(parents=True, exist_ok=True)
                            (work / "root" / rel).write_text(fill(text, work / "root", self.data), encoding="utf-8")
                        continue
                    cmd = [sys.executable, str(ROOT / "tools" / f"{step['tool']}.py")] + \
                        [fill(a, work / "root", self.data) for a in step["argv"]]
                    r = run_cli_cmd(cmd, dict(req, stdin=step.get("stdin")), work, self.cache_dir / "blobs")
                    if r["exit"] is not True and not step.get("may_fail"):
                        raise RuntimeError(f"setup of {case['id']} failed: {step} -> {r['stdout'][-400:]} {r['stderr'][-1500:]}")
                case["files"] = {rel: "" if h is None else {"blob": h} for rel, h in snapshot(work / "root", self.calls_dir / "blobs", big=req["big"]).items()}
                # The command then runs in a folder made from those files, as it will when judged
                shutil.rmtree(work)
                req = prepare_cli(case, work, self.data, self.calls_dir / "blobs")
            py = [sys.executable, str(ROOT / "tools" / f"{case['tool']}.py")]
            run_pre(case, lambda tool: [sys.executable, str(ROOT / "tools" / f"{tool}.py")], req, work, self.data,
                    self.cache_dir / "blobs")
            ans = run_cli_cmd(py + req["argv"], req, work, self.cache_dir / "blobs")
            ans.pop("stderr")
            return ans
        finally:
            shutil.rmtree(work.parent, ignore_errors=True)


def run_pre(case, program, req, work, data, blobs, timeout=600):
    """A case's `pre` steps: commands run by the implementation under test before the one judged (state only that
    implementation reads back, such as its park cache). Their output is not compared."""
    for step in case.get("pre") or ():
        if "write" in step:
            for rel, text in step["write"].items():
                (work / "root" / rel).parent.mkdir(parents=True, exist_ok=True)
                (work / "root" / rel).write_text(fill(text, work / "root", data), encoding="utf-8")
            continue
        run_cli_cmd(program(step["tool"]) + [fill(a, work / "root", data) for a in step["argv"]], req, work, blobs, timeout)


def cli_env(work, extra):
    env = {k: v for k, v in os.environ.items() if k not in ENV_KEYS and not k.startswith("RCT_")}
    env.update(HOME=str(work / "home"), XDG_CONFIG_HOME=str(work / "home" / ".config"), PYTHONDONTWRITEBYTECODE="1",
               LC_ALL="C.UTF-8", TZ="UTC")
    env.update({k: v.replace("$ROOT", str(work / "root")) for k, v in (extra or {}).items()})
    return env


def prepare_cli(case, work, data, blobs):
    """Makes the case's folder: work/root holds its files; returns argv with $ROOT, $REPO and $DATA filled in."""
    root = work / "root"
    root.mkdir(parents=True)
    (work / "home").mkdir()
    files = {}
    for rel, spec in (case.get("files") or {}).items():
        p = root / rel
        if rel.endswith("/"):
            p.mkdir(parents=True, exist_ok=True)
            continue
        p.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(spec, str):
            b = fill(spec, root, data).encode("utf-8")
        elif "copy" in spec:
            b = Path(fill(spec["copy"], root, data)).read_bytes()
        else:
            b = (blobs / spec["blob"][:2] / spec["blob"]).read_bytes()
        if b"$ROOT" in b:
            try:
                b = b.decode("utf-8").replace("$ROOT", str(root)).encode("utf-8")
            except UnicodeDecodeError:
                pass
        p.write_bytes(b)
        files[rel] = b
    argv = [fill(a, root, data) for a in case["argv"]]
    return {"argv": argv, "env": cli_env(work, case.get("env")), "stdin": case.get("stdin"), "http": case.get("http"),
            "big": (16 << 20) if case.get("big_files") else BIG_FILE}


def fill(s, root, data):
    return s.replace("$ROOT", str(root)).replace("$REPO", str(ROOT)).replace("$DATA", str(data))


def run_cli_cmd(cmd, req, work, blobs, timeout=600):
    root = work / "root"
    if req.get("http"):
        return run_server(cmd, req, work, blobs, timeout)
    try:
        p = subprocess.run(cmd, input=req.get("stdin") or "", capture_output=True, text=True, encoding="utf-8",
                           errors="replace", cwd=str(root), env=req["env"], timeout=timeout)
        code, out, err = p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired:
        code, out, err = "timeout", "", ""
    except OSError as e:
        code, out, err = f"failed to start: {e}", "", ""
    out = subs(out.replace(str(root), "$ROOT").replace(str(work / "home"), "$HOME").replace(str(ROOT), "$REPO").replace("\r\n", "\n"))
    return {"exit": code if isinstance(code, str) else (code == 0), "stdout": out,
            "files": snapshot(root, blobs, big=req.get("big", BIG_FILE)), "stderr": err[-3000:]}


def run_server(cmd, req, work, blobs, timeout):
    """A command that serves HTTP on localhost (a case's `http`: {"port", "requests": [{"method", "path", "body"?}]}):
    started, asked each request in turn once its port answers, then stopped with Ctrl+C (SIGINT). The answer's
    `http` lists each reply: {"status", "type", "body"} (JSON by value, text as text, anything else as a blob)."""
    import signal, socket, time, urllib.error, urllib.request
    root = work / "root"
    spec = req["http"]
    with open(work / "server.out", "w", encoding="utf-8") as out:
        proc = subprocess.Popen(cmd, stdout=out, stderr=subprocess.STDOUT, cwd=str(root), env=req["env"],
                                stdin=subprocess.DEVNULL, text=True)
        replies, up, t0 = [], False, time.time()
        while time.time() - t0 < timeout and proc.poll() is None:
            try:
                socket.create_connection(("127.0.0.1", spec["port"]), timeout=1).close()
                up = True
                break
            except OSError:
                time.sleep(0.2)
        if up:
            for r in spec["requests"]:
                body = r.get("body")
                data = json.dumps(body).encode() if body is not None and not isinstance(body, str) else \
                    (body.encode() if body is not None else None)
                rq = urllib.request.Request(f"http://127.0.0.1:{spec['port']}{r['path']}", data=data, method=r.get("method", "GET"),
                                            headers=dict({"Content-Type": "application/json"} if data is not None else {},
                                                         **r.get("headers", {})))
                try:
                    with urllib.request.urlopen(rq, timeout=timeout) as resp:
                        status, ctype, b = resp.status, resp.headers.get("Content-Type", ""), resp.read()
                except urllib.error.HTTPError as e:
                    status, ctype, b = e.code, e.headers.get("Content-Type", ""), e.read()
                except OSError as e:
                    status, ctype, b = f"failed: {e}", "", b""
                kind = ctype.split(";")[0].strip()
                if kind == "application/json":
                    try:
                        value = json.loads(b)
                    except ValueError:
                        value = b.decode("utf-8", "replace")
                elif kind.startswith("text/"):
                    value = b.decode("utf-8", "replace")
                else:
                    value = {"blob": put_blob(blobs, b)}
                value = json.loads(subs(json.dumps(value).replace(str(root), "$ROOT")))
                replies.append({"status": status, "type": kind, "body": value})
        if proc.poll() is None:
            proc.send_signal(signal.SIGINT)
            try:
                proc.wait(timeout=20)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
    text = (work / "server.out").read_text(encoding="utf-8", errors="replace")
    text = subs(text.replace(str(root), "$ROOT").replace(str(ROOT), "$REPO"))
    return {"exit": up, "stdout": text, "http": replies, "files": snapshot(root, blobs, big=req.get("big", BIG_FILE)),
            "stderr": ""}


def main(argv):
    name = argv[argv.index("--suite") + 1]
    data = data_dir(argv)
    suite = load_suite(name)
    max_per_fn = int(argv[argv.index("--max") + 1]) if "--max" in argv else getattr(suite, "MAX_PER_FN", 60)
    sys.path.insert(0, str(ROOT / "tools"))
    rec = Recorder(suite, data, max_per_fn)
    saved_env = dict(os.environ)
    os.environ["HOME"] = str(rec.root / "home")
    os.environ["XDG_CONFIG_HOME"] = str(rec.root / "home" / ".config")
    os.environ.pop("RCT_SCREENSAVER_HOME", None)
    (rec.root / "home").mkdir()
    tempfile.tempdir = str(rec.root)
    try:
        for t in getattr(suite, "TARGETS", ()):
            rec.wrap(t)
        if hasattr(suite, "scenarios"):
            with contextlib.redirect_stdout(io.StringIO()):
                suite.scenarios(rec)
    finally:
        tempfile.tempdir = None
        os.environ.clear()
        os.environ.update(saved_env)
    for case in getattr(suite, "CLI", ()):
        ans = rec.run_cli(case)
        rec.cases.append(dict(case, kind="cli"))
        rec.answers.append(dict(ans, id=case["id"]))
    with open(rec.calls_dir / "cases.jsonl", "w", encoding="utf-8") as f:
        for c in rec.cases:
            f.write(json.dumps(c, ensure_ascii=False) + "\n")
    with open(rec.cache_dir / "expected.jsonl", "w", encoding="utf-8") as f:
        for a in rec.answers:
            f.write(json.dumps(a, ensure_ascii=False) + "\n")
    counts = {}
    for c in rec.cases:
        counts[c.get("fn") or "cli:" + c["tool"]] = counts.get(c.get("fn") or "cli:" + c["tool"], 0) + 1
    for k in sorted(counts):
        print(f"  {k}: {counts[k]}")
    missing = [t for t in getattr(suite, "TARGETS", ()) if t not in counts]
    if missing:
        print("  no cases for: " + ", ".join(missing))
    print(f"recorded {len(rec.cases)} cases in {rec.calls_dir}")
    shutil.rmtree(rec.root.parent.parent, ignore_errors=True)


if __name__ == "__main__":
    main(sys.argv[1:])
