#!/usr/bin/env python3
"""Judges a port against a recorded call suite (record.py; protocol.md "Call suites").

    python3 rewrite/check/calls.py --suite NAME --driver "<command>" [--cli "<command>"] [--only P1,P2]
                                   [--data DIR] [--log FILE] [--note TEXT] [--timeout S] [--verbose]

--driver runs the call cases through a driver (protocol.md); --cli runs the command-line cases as
`<command> <tool> <argv...>`. Either may be left out: its cases are then skipped (and not counted).
--only keeps cases whose id starts with one of the comma-separated prefixes (a function name works).
The last line printed is always: SUMMARY suite=<s> cases=<n> passed=<p> failed=<f> seconds=<t>
"""
import datetime, fnmatch, importlib.util, json, os, re, shlex, shutil, sys, tempfile, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from common import ROOT, data_dir  # noqa: E402
import tagged  # noqa: E402
from record import ENV_KEYS, load_suite, prepare_cli, run_cli_cmd, run_pre, snapshot, subst  # noqa: E402
from run import Driver, arg  # noqa: E402

NUM = re.compile(r"-?\d+(?:\.\d+)?(?:[eE][-+]?\d+)?")


IGNORE = {}


def blob(folder, h):
    return (folder / h[:2] / h).read_bytes()


def compare_files(exp, got, exp_blobs, got_blobs, out, path="files"):
    for rel in sorted(set(exp) | set(got)):
        if rel not in got:
            out.append((f"{path}:{rel}", "present", "missing"))
            continue
        if rel not in exp:
            out.append((f"{path}:{rel}", "absent", "written"))
            continue
        if exp[rel] == got[rel]:
            continue
        if exp[rel] is None or got[rel] is None:
            out.append((f"{path}:{rel}", "folder" if exp[rel] is None else "file", "folder" if got[rel] is None else "file"))
            continue
        compare_bytes(rel, blob(exp_blobs, exp[rel]), blob(got_blobs, got[rel]), f"{path}:{rel}", out)
        if len(out) > 8:
            return


ZIP_ROOT = re.compile(rb"(?:/[\w.-]+)+?/w\d*/root")  # a scratch folder's path inside a zip member (record.py, calls.py)


def drop_keys(v, keys):
    if isinstance(v, dict):
        for k in keys:
            v.pop(k, None)
        v = v.values()
    if isinstance(v, (list, type({}.values()))):
        for x in v:
            drop_keys(x, keys)


def compare_http(exp, got, exp_blobs, got_blobs, out):
    if len(exp) != len(got):
        out.append(("http.replies", len(exp), len(got)))
    for i, (e, g) in enumerate(zip(exp, got)):
        label = f"http[{i}]"
        if e["status"] != g["status"] or e["type"] != g["type"]:
            out.append((label, f"{e['status']} {e['type']}", f"{g['status']} {g['type']}"))
            continue
        eb, gb = e["body"], g["body"]
        if isinstance(eb, dict) and set(eb) == {"blob"} and isinstance(gb, dict) and set(gb) == {"blob"}:
            if eb != gb:
                compare_bytes("reply", blob(exp_blobs, eb["blob"]), blob(got_blobs, gb["blob"]), label, out)
        elif isinstance(eb, str) and isinstance(gb, str):
            text_diff(eb, gb, label, out)
        else:
            tagged.same(eb, gb, label, out)


def zip_members(b):
    import io, zipfile
    with zipfile.ZipFile(io.BytesIO(b)) as z:
        return {i.filename: z.read(i) for i in z.infolist() if not i.is_dir()}


def compare_bytes(rel, e, g, label, out):
    """Two files' bytes: images by pixels, zips member by member (their headers hold times), JSON by value,
    text with numbers within the tolerance, anything else by tagged.canon."""
    if e[:8] == g[:8] == b"\x89PNG\r\n\x1a\n":
        why = png_close(e, g)
        if why:
            out.append((label, "the expected image", why))
        return
    if e[:4] == g[:4] == b"PK\x03\x04":
        try:
            em, gm = zip_members(e), zip_members(g)
        except Exception as x:
            out.append((label, "a zip", f"an unreadable zip ({x})"))
            return
        if list(em) != list(gm):
            out.append((label + ".members", list(em)[:12], list(gm)[:12]))
        for name in em:
            if name in gm and em[name] != gm[name]:
                compare_bytes(name, ZIP_ROOT.sub(b"$ROOT", em[name]), ZIP_ROOT.sub(b"$ROOT", gm[name]), f"{label}!{name}", out)
        return
    try:
        e.decode("utf-8"), g.decode("utf-8")
    except UnicodeDecodeError:
        if tagged.canon(e) != tagged.canon(g):
            out.append((label, f"{len(e)} bytes", f"{len(g)} bytes, different"))
        return
    try:
        ej, gj = json.loads(e), json.loads(g)
    except ValueError:
        ej = gj = None
    if ej is not None and gj is not None:
        for pat, keys in IGNORE.items():  # (a suite's FILE_IGNORE: members a port writes its own way, at any depth)
            if fnmatch.fnmatch(rel, pat):
                drop_keys(ej, keys), drop_keys(gj, keys)
        tagged.same(ej, gj, label, out)
    else:
        text_diff(e.decode("utf-8", "replace"), g.decode("utf-8", "replace"), label, out)


def png_close(e, g):
    """None when two PNGs match: same size, colour type and palette, and every channel value within 2 (at most
    0.05% of them further off: antialiasing rounds float coverage); else why not."""
    try:
        a, b = tagged.png_pixels(e), tagged.png_pixels(g)
    except Exception as x:
        return f"an unreadable PNG ({x})"
    if a[:10] != b[:10]:
        return "a different size or format"
    if len(a) != len(b):
        return "a different size"
    far = sum(1 for x, y in zip(a[10:], b[10:]) if abs(x - y) > 2)
    if far > 0.0005 * (len(a) - 10):
        return f"{far} of {len(a) - 10} channel values more than 2 off"
    return None


def text_diff(e, g, path, out):
    """Texts equal apart from numbers, and numbers within the tolerance."""
    el, gl = e.replace("\r\n", "\n").split("\n"), g.replace("\r\n", "\n").split("\n")
    if len(el) != len(gl):
        out.append((path + ".lines", len(el), len(gl)))
    for i, (a, b) in enumerate(zip(el, gl)):
        if a == b:
            continue
        if NUM.sub("#", a) != NUM.sub("#", b):
            out.append((f"{path}:{i + 1}", a[:160], b[:160]))
            return
        for x, y in zip(NUM.findall(a), NUM.findall(b)):
            xv, yv = float(x), float(y)
            if not tagged.close(xv, yv):
                out.append((f"{path}:{i + 1}", a[:160], b[:160]))
                return


def fmt(diffs):
    return "; ".join(f"{p}: expected {e} got {g}" for p, e, g in diffs[:5]) + (
        f"; ... {len(diffs) - 5} more" if len(diffs) > 5 else "")


def judge_call(case, exp, got, root, exp_blobs, got_blobs, suite):
    if isinstance(got, str):
        return [("answer", "an answer", got)]
    if not isinstance(got, dict) or "ok" not in got:
        return [("answer", "an object with ok", str(got)[:120])]
    if got.get("error") == "unsupported":
        return [("answer", "an answer", "unsupported")]
    if "raised" in exp:
        return [] if got.get("ok") is False else [("ok", f"false (Python raises {exp['raised']})", "true")]
    if got.get("ok") is not True:
        return [("ok", "true", f"false: {str(got.get('error'))[:200]}")]
    got = subst(got, str(root), "$ROOT")
    hook = getattr(suite, "judge", None)
    if hook:
        res = hook(case, exp, got)
        if res is not None:
            return res
    out = []
    tagged.same(exp["result"], got.get("result"), "result", out)
    if exp.get("stdout") or got.get("stdout"):
        text_diff(exp.get("stdout") or "", got.get("stdout") or "", "stdout", out)
    for i, v in (exp.get("argsAfter") or {}).items():
        ga = got.get("args")
        if not isinstance(ga, list) or int(i) >= len(ga):
            out.append((f"args[{i}]", "the argument after the call", "none"))
        else:
            tagged.same(v, ga[int(i)], f"args[{i}] after", out)
    if "files" in exp:
        compare_files(exp["files"], snapshot(root, got_blobs), exp_blobs, got_blobs, out)
    return out


def main(argv):
    name = arg(argv, "--suite")
    if not name or not ({"--driver", "--cli"} & set(argv)):
        print(__doc__)
        return 2
    data = data_dir(argv)
    suite = load_suite(name)
    IGNORE.update(getattr(suite, "FILE_IGNORE", {}))
    calls_dir, cache_dir = data / "calls" / name, data / "cache" / name
    cases = [json.loads(l) for l in open(calls_dir / "cases.jsonl", encoding="utf-8")]
    expected = {a["id"]: a for a in (json.loads(l) for l in open(cache_dir / "expected.jsonl", encoding="utf-8"))}
    prefixes = [p for p in (arg(argv, "--only") or "").split(",") if p]
    excluded = json.loads((cache_dir / "excluded.json").read_text()) if (cache_dir / "excluded.json").exists() else {}
    todo = [c for c in cases if (not prefixes or any(c["id"].startswith(p) for p in prefixes)) and c["id"] not in excluded
            and (("--cli" in argv) if c.get("kind") == "cli" else ("--driver" in argv))]
    # Cases on one park together (a driver can keep the park it rebuilt references from)
    order = {id(c): i for i, c in enumerate(todo)}
    todo.sort(key=lambda c: (json.dumps((c.get("refs") or {}).get("park"), sort_keys=True), order[id(c)]))
    timeout = float(arg(argv, "--timeout", 180))
    t0 = time.time()
    scratch = Path(tempfile.mkdtemp(prefix="calls-")).resolve()
    got_blobs = scratch / "blobs"
    cli = shlex.split(arg(argv, "--cli") or "")
    if cli and os.path.exists(cli[0]):
        cli[0] = os.path.abspath(cli[0])  # (the command runs in the case's own folder)
    driver = None
    if "--driver" in argv and any(c.get("kind") != "cli" for c in todo):
        driver = Driver(shlex.split(arg(argv, "--driver")), timeout)
        try:
            driver.start()
        except Exception as e:
            print(f"driver failed to start: {e}")
            print(f"SUMMARY suite={name} cases={len(todo)} passed=0 failed={len(todo)} seconds={time.time() - t0:.1f}")
            return 2
    passed = failed = 0
    for n, case in enumerate(todo):
        exp = expected[case["id"]]
        work = scratch / f"w{n}"
        if case.get("kind") == "cli":
            req = prepare_cli(case, work, data, calls_dir / "blobs")
            run_pre(case, lambda tool: cli + [tool], req, work, data, got_blobs, timeout)
            ans = run_cli_cmd(cli + [case["tool"]] + req["argv"], req, work, got_blobs, timeout)
            diffs = []
            if ans["exit"] != exp["exit"]:
                diffs.append(("exit", "success" if exp["exit"] is True else exp["exit"], "success" if ans["exit"] is True else ans["exit"]))
            if case.get("compare", {}).get("stdout", True):
                text_diff(exp["stdout"], ans["stdout"], "stdout", diffs)
            if case.get("compare", {}).get("files", True):
                compare_files(exp["files"], ans["files"], cache_dir / "blobs", got_blobs, diffs)
            if "http" in exp:
                compare_http(exp["http"], ans.get("http") or [], cache_dir / "blobs", got_blobs, diffs)
        else:
            root = work / "root"
            root.mkdir(parents=True)
            (root / "home").mkdir()
            for rel, h in (case.get("files") or {}).items():
                p = root / rel
                if h is None:
                    p.mkdir(parents=True, exist_ok=True)
                else:
                    p.parent.mkdir(parents=True, exist_ok=True)
                    b = blob(calls_dir / "blobs", h)
                    if b"$ROOT" in b:
                        try:
                            b = b.decode("utf-8").replace("$ROOT", str(root)).encode("utf-8")
                        except UnicodeDecodeError:
                            pass
                    p.write_bytes(b)
            req = subst({"op": "call", "fn": case["fn"], "params": case["params"], "args": case["args"],
                         "env": case.get("env", {}), **({"refs": case["refs"]} if "refs" in case else {})},
                        "$ROOT", str(root))
            got = driver.ask(req)
            diffs = judge_call(case, exp, got, root, cache_dir / "blobs", got_blobs, suite)
        shutil.rmtree(work, ignore_errors=True)
        if diffs:
            failed += 1
            print(f"FAIL {case['id']}: {fmt(diffs)}")
        else:
            passed += 1
            if "--verbose" in argv:
                print(f"ok   {case['id']}")
    if driver:
        driver.stop()
    shutil.rmtree(scratch, ignore_errors=True)
    secs = time.time() - t0
    if arg(argv, "--log"):
        log = Path(arg(argv, "--log"))
        new = not log.exists()
        with open(log, "a", encoding="utf-8") as fh:
            if new:
                fh.write("time_utc\tsuite\tcases\tpassed\tfailed\tnote\n")
            now = datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds")
            fh.write(f"{now}\t{name}\t{len(todo)}\t{passed}\t{failed}\t{arg(argv, '--note', '')}\n")
    print(f"SUMMARY suite={name} cases={len(todo)} passed={passed} failed={failed} seconds={secs:.1f}")
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
