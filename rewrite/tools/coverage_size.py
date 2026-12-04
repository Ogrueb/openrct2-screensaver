#!/usr/bin/env python3
"""Join a worker's coverage list to the Python sizes: the pilot's denominator.

    python3 rewrite/tools/coverage_size.py <worker>-coverage.tsv [more lists] [--out coverage-lines.json]

Each list has the header py_function, file, used, note (used = yes, partial or no), one row per
unit as rewrite/tools/pysize.py names them. Lines are summed by `used`; rows naming no known
unit, and units of the listed files missing from the list, are reported so the lead can resolve
them by hand. Low size = yes lines; high size = yes + partial lines.
"""
import csv, json, sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import pysize

ROOT = Path(__file__).resolve().parents[2]


def join(paths):
    rows = []
    for p in paths:
        with open(p, encoding="utf-8", newline="") as fh:
            rows += list(csv.DictReader(fh, delimiter="\t"))
    files = sorted({r["file"] for r in rows})
    size = {f: pysize.sizes(ROOT / f) for f in files}
    lines = {"yes": 0, "partial": 0, "no": 0}
    unmatched, seen = [], set()
    for r in rows:
        n = size.get(r["file"], {}).get(r["py_function"])
        if n is None or r["used"] not in lines:
            unmatched.append([r["used"], r["file"], r["py_function"]])
            continue
        lines[r["used"]] += n
        seen.add((r["file"], r["py_function"]))
    missing = [[f, u, n] for f in files for u, n in size[f].items() if (f, u) not in seen]
    total = sum(n for f in files for n in size[f].values())
    return {"lines": lines, "low_size": lines["yes"], "high_size": lines["yes"] + lines["partial"],
            "file_lines": total, "unmatched": unmatched, "missing": missing}


def main(argv):
    lists = [a for i, a in enumerate(argv) if not a.startswith("--") and (i == 0 or argv[i - 1] != "--out")]
    if not lists:
        print(__doc__)
        return 2
    out = join(lists)
    text = json.dumps(out, indent=1)
    if "--out" in argv:
        Path(argv[argv.index("--out") + 1]).write_text(text + "\n", encoding="utf-8")
    print(text)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
