"""Call suite `game` (batch E): the tools that drive the game or read what it wrote: tools/perfreport.py,
tools/perfrun.py, tools/renderviews.py and tools/drawviews.py.

The game is rewrite/check/fixtures/fake-openrct2 (read it): its `screenshot` writes a PNG whose colours follow from
its arguments, and the screensaver mode with `--perf-log` writes a synthetic perf log (frame times from the sandbox's
config.ini) and quits. Scenarios: every unit test in tools/tests, perfreport on synthetic logs and run folders, and
the four command lines in fresh folders; drawviews is a local web server, so its case starts it, asks it the page's
requests (`http`) and stops it with Ctrl+C.

Run folders are named with the time they started (perfrun): `SUBS` writes the stamp as STAMP in paths, files and
output. run.json's machine facts (Python version, platform, the repository's commit) are not compared."""
import json, os, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
FAKE = str(ROOT / "rewrite" / "check" / "fixtures" / "fake-openrct2")

TARGETS = (["perfreport." + f for f in """parse_log read_log parse_load label_frames pct rnd frame_stats worst_frames
linear_fit correlation memory_stats sim_size switches analyse_log find_cells summarise_cell analyse_run compare
compare_pairs fmt table markdown load_report""".split()] +
           ["perfrun." + f for f in """load_suite merge_cell cell_order ini_value patch_ini build_key park_size spread
park_paths""".split()] +
           ["renderviews." + f for f in """file_hash saved_rotation to_screen overlay track_label event_label views_key
park_info total_frame route_overlay""".split()] +
           ["drawviews." + f for f in "to_screen to_world render_plan park_box default_screen clean_view page_state".split()])
FS = {"perfreport.read_log", "perfreport.analyse_log", "perfreport.find_cells", "perfreport.analyse_run",
      "perfreport.load_report", "perfrun.load_suite", "perfrun.park_paths", "perfrun.park_size", "renderviews.file_hash",
      "renderviews.park_info", "renderviews.saved_rotation", "drawviews.default_screen", "drawviews.park_box"}
MAX_PER_FN = 40
SUBS = [(r"(quick|tiny|crashy)-\d{8}-\d{6}", r"\1-STAMP"),
        # perfrun's build folders are named by a hash of the playlist's absolute path, which is the case folder's
        (r"(build[/\\])[0-9a-f]{8}\b", r"\1KEY"), (r"(building [^\n]*\()[0-9a-f]{8}\)", r"\1KEY)"),
        (r"(built|rendered) \d{4}-\d\d-\d\d \d\d:\d\d", r"\1 TIME"),  # (the contact sheet's clock times)
        (r"(commit )[0-9a-f]{7,40}\b", r"\1COMMIT")]  # (report.md's machine line: the checkout's commit)
FILE_IGNORE = {"*generator.json": ["python", "script"], "*report.json": ["commit"], "*run.json": ["python", "platform", "processor", "machine", "commit", "gpu", "power plan", "busy processes"]}
DROP_FILES = ["*/user/plugin/*", "*/user/sequence/*", "*/user/object",
              "draw/renders/*"]  # (drawviews renders in the background: what is done when the server stops is a race)

TINY = """name = "Pipe Tiny"
order = "playlist"

[views]
motion = "static"

[[park]]
file = "$DATA/parks/201022-rct2-collabo-canary_mines.park"

[[park]]
file = "$DATA/zips/230116-rct2-lurker-tin_train.zip"
"""
SUITE = """name = "tiny"
playlist = "tiny.toml"
seconds = 40
repeats = 2
warmup = 5
cooldown = 0

[base.config]
general = {window_scale = 2.0}

[base.settings]
speed = 1

[[cell]]
name = "software"
config = {general = {drawing_engine = 0}}

[[cell]]
name = "opengl"
config = {general = {drawing_engine = 2}}
settings = {titleMusic = "off"}
build = {pan = 0.3}
"""
CRASHY = """name = "crashy"
playlist = "tiny.toml"
seconds = 20
repeats = 1
cooldown = 0

[[cell]]
name = "crashes"
config = {general = {crash = 1}}
"""
CONFIG = "[general]\nwindow_scale = 1.0\ndrawing_engine = 1\n\n[sound]\ntitle_music = 1\n"


def scenarios(rec):
    sys.path.insert(0, str(ROOT / "tools"))
    sys.path.insert(0, str(ROOT / "tools" / "tests"))
    import perfreport, perfrun, renderviews, drawviews
    print("  unit tests", file=sys.stderr)
    rec.unittests(None)
    from test_perfreport import synth_log
    r = rec.root
    print("  perf logs", file=sys.stderr)
    run = r / "run-a"
    for i, kw in enumerate([{}, {"paint_pan": 30.0}, {"leak_mb_per_switch": 4.0, "slow_park": "Big Park"},
                            {"input_at": 40, "crash": True}]):
        cell = run / ("cell%d" % (i // 2)) / ("r%d" % (i % 2 + 1))
        cell.mkdir(parents=True)
        (cell / "perf.log").write_text("\n".join(synth_log(seconds=120, **kw)) + "\n")
        (cell / "cell.json").write_text(json.dumps({"cell": "cell%d" % (i // 2), "repeat": i % 2 + 1, "crashed": kw.get("crash", False)}))
    for args in (["perfreport.py", str(run), "--quiet"], ["perfreport.py", str(run / "cell0" / "r1" / "perf.log"), "--warmup", "10"],
                 ["perfreport.py", str(run), "--compare", str(run / "report.json"), "--pairs", '[["cell0", "cell1"]]']):
        old = sys.argv
        sys.argv = args
        try:
            perfreport.main()
        except (SystemExit, Exception) as e:
            print(f"  perfreport: {e}", file=sys.stderr)
        sys.argv = old
    print("  perfrun", file=sys.stderr)
    (r / "suite.toml").write_text(SUITE)
    (r / "tiny.toml").write_text(TINY.replace("$DATA", str(rec.data)))
    try:
        s = perfrun.load_suite(str(r / "suite.toml"))
        perfrun.cell_order(s["cells"], 2)
    except Exception as e:
        print(f"  perfrun: {e}", file=sys.stderr)
    for args in (["perfrun.py", "sample", str(rec.data / "parks"), "--count", "5", "--out", str(r / "sample.toml")],
                 ["perfrun.py", "sample", str(r / "tiny.toml"), "--count", "2", "--out", str(r / "s2.toml"), "--survey-views"]):
        old = sys.argv
        sys.argv = args
        try:
            perfrun.main()
        except (SystemExit, Exception) as e:
            print(f"  perfrun: {e}", file=sys.stderr)
        sys.argv = old
    print("  renders", file=sys.stderr)
    import mksequence
    try:
        res = mksequence.build(str(r / "tiny.toml"), str(r / "out"), use_edits=False)
        for args in (["renderviews.py", str(r / "out" / "Pipe Tiny.playlist.json"), "--openrct2", FAKE, "-o", str(r / "renders"),
                      "--size", "320x180", "--angles"],):
            old = sys.argv
            sys.argv = args
            renderviews.main()
            sys.argv = old
        (r / "user").mkdir(exist_ok=True)
        (r / "user" / "config.ini").write_text(CONFIG)
        drawviews.default_screen(str(r / "user"))
        screen = (640, 360)
        store = r / "tiny.views.json"
        state = drawviews.page_state(res, screen, "--screen", str(store), {})
        for park in res["parks"]:
            for rot in range(4):
                drawviews.render_plan(park.get("box") or drawviews.park_box(str(r / "out" / "Pipe Tiny" / park["fileName"])), rot)
        drawviews.park_box(str(rec.data / "parks" / "201022-rct2-collabo-canary_mines.park"))
        for v in [{"x": 60, "y": 55, "z": 80, "zoom": 0, "rotation": 5, "hold": 9.04, "manual": True, "pan": 0.333},
                  {"x": 70.123, "y": 60, "z": 80, "zoom": -4, "rotation": 1, "hold": 0.2, "holdSet": True},
                  {"x": 5000, "y": 1, "z": 0, "zoom": 0, "rotation": 0, "hold": 5}]:
            try:
                drawviews.clean_view(v)
            except ValueError:
                pass
    except (SystemExit, Exception) as e:
        print(f"  renders: {type(e).__name__}: {e}", file=sys.stderr)


def _cli(cid, tool, argv, **kw):
    return dict({"id": cid, "tool": tool, "argv": argv}, **kw)


_perf_files = {"suite.toml": SUITE, "crashy.toml": CRASHY, "tiny.toml": TINY, "user/config.ini": CONFIG, "user/object/": "",
               "perf/": ""}
_build = {"tool": "mksequence", "argv": ["$ROOT/tiny.toml", "-o", "$ROOT/out", "--ignore-edits"]}
_draw = ["$ROOT/tiny.toml", "--openrct2", FAKE, "--screen", "640x360", "--user-dir", "$ROOT/user", "-o", "$ROOT/draw",
         "--no-browser"]

CLI = [
    _cli("cli/perfrun-run", "perfrun", ["run", "$ROOT/suite.toml", "--exe", FAKE, "--out", "$ROOT/perf",
                                        "--user-dir", "$ROOT/user", "--seconds", "40"], files=_perf_files),
    _cli("cli/perfrun-dry", "perfrun", ["run", "$ROOT/suite.toml", "--out", "$ROOT/perf", "--user-dir", "$ROOT/user",
                                        "--dry-run", "--only", "opengl"], files=_perf_files),
    _cli("cli/perfrun-crash", "perfrun", ["run", "$ROOT/crashy.toml", "--exe", FAKE, "--out", "$ROOT/perf",
                                          "--user-dir", "$ROOT/user", "--keep-sandboxes"], files=_perf_files),
    _cli("cli/perfrun-no-exe", "perfrun", ["run", "$ROOT/suite.toml", "--out", "$ROOT/perf", "--user-dir", "$ROOT/user"],
         files=_perf_files),
    _cli("cli/perfrun-sample", "perfrun", ["sample", "$DATA/parks", "--count", "6", "--out", "$ROOT/sample.toml", "--scripts"]),
    _cli("cli/perfrun-baseline", "perfrun", ["baseline", "$ROOT/perf/tiny-STAMP", "tiny-test"], files=_perf_files,
         setup=[{"tool": "perfrun", "argv": ["run", "$ROOT/suite.toml", "--exe", FAKE, "--out", "$ROOT/perf",
                                             "--user-dir", "$ROOT/user", "--seconds", "40", "--only", "software"]}],
         compare={"files": True}),
    _cli("cli/perfreport-run", "perfreport", ["$ROOT/perf/tiny-STAMP", "--warmup", "5", "--threshold", "2"],
         files=_perf_files, setup=[{"tool": "perfrun", "argv": ["run", "$ROOT/suite.toml", "--exe", FAKE, "--out", "$ROOT/perf",
                                                                 "--user-dir", "$ROOT/user", "--seconds", "40"]}]),
    _cli("cli/perfreport-log", "perfreport", ["$ROOT/p.log", "--out", "$ROOT/rep"], files={"rep/": ""},
         setup=[{"write": {"p.log": "# rct-screensaver perf log 1\n"}}]),
    _cli("cli/renderviews", "renderviews", ["$ROOT/out/Pipe Tiny.playlist.json", "--openrct2", FAKE, "-o", "$ROOT/renders",
                                            "--size", "480x270", "--angles"], files={"tiny.toml": TINY}, setup=[_build]),
    _cli("cli/renderviews-reuse", "renderviews", ["$ROOT/out/Pipe Tiny.playlist.json", "--openrct2", FAKE, "-o", "$ROOT/renders2",
                                                  "--size", "480x270", "--reuse", "$ROOT/renders", "--park", "Canary"],
         files={"tiny.toml": TINY}, setup=[_build, {"tool": "renderviews", "argv": ["$ROOT/out/Pipe Tiny.playlist.json",
                                                    "--openrct2", FAKE, "-o", "$ROOT/renders", "--size", "480x270"]}]),
    _cli("cli/drawviews", "drawviews", _draw + ["--port", "18791"], files={"tiny.toml": TINY, "user/config.ini": CONFIG},
         http={"port": 18791, "requests": [
             {"path": "/"},
             {"path": "/api/state"},
             {"path": "/api/render?park=0&rotation=0"},
             {"path": "/api/render?park=1&rotation=7"},
             {"path": "/image?park=0&rotation=2"},
             {"path": "/api/render?park=9&rotation=0"},
             {"method": "POST", "path": "/api/save", "body": {"park": 0, "views": []}},
             {"method": "POST", "path": "/api/save", "headers": {"X-Draw-Views": "1"}, "body": {"park": 0, "views": [
                 {"x": 60, "y": 55, "z": 80, "zoom": 0, "rotation": 5, "hold": 9.04, "manual": True, "pan": 0.333},
                 {"x": 70.123, "y": 60, "z": 80, "zoom": -4, "rotation": 1, "hold": 0.2, "holdSet": True}]}},
             {"path": "/api/state"},
             {"method": "POST", "path": "/api/save", "headers": {"X-Draw-Views": "1"},
              "body": {"park": 1, "views": [{"x": 5000, "y": 1, "z": 0, "zoom": 0, "rotation": 0, "hold": 5}]}},
             {"method": "POST", "path": "/api/reset", "headers": {"X-Draw-Views": "1"}, "body": {"park": 0}},
             {"method": "POST", "path": "/api/save", "headers": {"X-Draw-Views": "1"}, "body": {"park": 1, "views": []}},
             {"path": "/api/state"},
             {"path": "/nothing"}]}),
]
