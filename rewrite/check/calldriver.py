#!/usr/bin/env python3
"""The Python answering a call suite through the driver protocol: replays each call on tools/.

    python3 rewrite/check/calldriver.py --suite NAME

The lead's test of a recorded suite (the Python against its own answers). Arguments carried as
{"__ref__": name} are rebuilt by the suite's resolve_ref(name, request), when it has one.
"""
import json, os, sys, traceback
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from common import ROOT  # noqa: E402
import tagged  # noqa: E402
from record import ENV_KEYS, load_suite  # noqa: E402

sys.path.insert(0, str(ROOT / "tools"))


def mutate(v, f):
    """The lead's test of the judge: numbers scaled by f, strings changed, lists cut by one."""
    if isinstance(v, bool) or v is None:
        return v
    if isinstance(v, (int, float)):
        return v * f if v else 1
    if isinstance(v, str):
        return v + "~"
    if isinstance(v, list):
        return [mutate(x, f) for x in v[:-1]] if v else [0]
    if isinstance(v, dict):
        return {k: mutate(x, f) for k, x in v.items()}
    return v


def main():
    suite = load_suite(sys.argv[sys.argv.index("--suite") + 1])
    import importlib
    for line in sys.stdin:
        req = json.loads(line)
        if req["op"] == "hello":
            ans = {"ok": True, "protocol": 1, "name": "python"}
        else:
            try:
                for k in ENV_KEYS:
                    os.environ.pop(k, None)
                os.environ.update(req.get("env") or {})
                mod, fn = req["fn"].split(".", 1)
                f = getattr(importlib.import_module(mod), fn)
                made = {}

                def ref(name):
                    if name not in made:
                        made[name] = suite.resolve_ref(name, req, made)
                    return made[name]
                args = [tagged.decode(a, ref) for a in req["args"]]
                import contextlib, io
                buf = io.StringIO()
                with contextlib.redirect_stdout(buf):
                    import inspect
                    kinds = [x.kind for x in inspect.signature(f).parameters.values()]
                    kw = args.pop() if kinds and kinds[-1] == inspect.Parameter.VAR_KEYWORD and len(args) == len(kinds) else {}
                    star = args.pop() if inspect.Parameter.VAR_POSITIONAL in kinds and len(args) == kinds.index(inspect.Parameter.VAR_POSITIONAL) + 1 else ()
                    res = f(*args, *star, **kw)
                    args += ([list(star)] if star else []) + ([kw] if kw else [])
                ans = {"ok": True, "found": True, "stdout": buf.getvalue(), "result": tagged.encode(res, {id(v): k for k, v in made.items()}),
                       "args": tagged.encode(args, {id(v): k for k, v in made.items()})}
            except BaseException as e:
                ans = {"ok": False, "found": True, "error": f"{type(e).__name__}: {e}",
                       "trace": traceback.format_exc()[-400:]}
        if os.environ.get("CALLDRIVER_MUTATE") and ans.get("ok") and "result" in ans:
            ans["result"] = mutate(ans["result"], float(os.environ["CALLDRIVER_MUTATE"]))
        sys.stdout.write(json.dumps(ans) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
