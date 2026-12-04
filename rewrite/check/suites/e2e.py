"""Suite `e2e`: the joined program end to end against the Python, on every test park. Command-line cases only:
builds of the 21 test parks (playlists/all.toml in the data folder) under a few option sets, an install into a fresh
user folder and a live build of it, the importer on every example download, and the ride survey of the library.
Run with --cli rewrite/target/release/rct."""

ALL = "$DATA/playlists/all.toml"
USER = ["--user-dir", "$ROOT/user"]


def _mk(cid, *argv, **kw):
    return dict({"id": cid, "tool": "mksequence", "argv": list(argv)}, **kw)


CLI = [
    _mk("e2e/build-all", ALL, "-o", "$ROOT/out", "--route", "--animations", files={"x/": ""}),
    _mk("e2e/build-all-variants", ALL, "-o", "$ROOT/out", "--set", "circuit_variants=3", "--set", "circuit_reverse=true",
        "--set", "ride_pans=2", "--set", "pan='auto'", files={"x/": ""}),
    _mk("e2e/build-all-static-random", ALL, "-o", "$ROOT/out", "--set", "motion='static'", "--set", "route='random'",
        "--layout", "stock", files={"x/": ""}),
    _mk("e2e/build-all-window", ALL, "-o", "$ROOT/out", "--set", "screen=[1280, 720]", "--set", "window=[1280, 720]",
        "--set", "events=false", "--ignore-profiles", files={"x/": ""}),
    _mk("e2e/install-all", ALL, "-o", "$ROOT/out", "--install", *USER, files={"user/": ""}),
    _mk("e2e/live-build-all", "--live-build", "Rewrite Check All", *USER, files={"user/": ""},
        setup=[{"tool": "mksequence", "argv": [ALL, "-o", "$ROOT/out", "--install", *USER]}]),
    {"id": "e2e/importparks-examples", "tool": "importparks", "argv": ["$DATA/zips", "-o", "$ROOT/lib", *USER,
     "--name", "Examples"], "files": {"user/": ""}},
    {"id": "e2e/ridesurvey-all", "tool": "ridesurvey", "argv": [ALL, "-o", "$ROOT/survey.txt"]},
]
FILE_IGNORE = {"*generator.json": ["python", "script"], "*survey.json": ["seconds"]}
DROP_FILES = ["*.pkl", "*park-cache/code.txt"]
