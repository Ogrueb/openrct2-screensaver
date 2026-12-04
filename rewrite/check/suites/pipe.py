"""Call suite `pipe` (batch C): the generator's pipeline in tools/mksequence.py (resolve_park onwards: the build, its
cache, edits and settings, install, the live tasks the game starts, the gallery), tools/importparks.py,
tools/bakelive.py, tools/bundle.py, tools/ridesurvey.py and tools/viewstability.py.

Scenarios: every unit test in tools/tests, builds of a small playlist (four test parks) with and without edits,
installs into a user folder, every live task on it, imports of generated downloads through a fake `openrct2`
(rewrite/check/fixtures/fake-openrct2), bundles out and in. The command-line cases do the same through the tools'
own command lines, each in a fresh folder whose files were made by the Python (record.py `setup`), so a port is
judged on the last command alone.

A port writes generator.json naming itself, not a Python and a script: those two members are not compared."""
import contextlib, io, json, os, shutil, sys, zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "rewrite" / "check"))
from common import data_dir  # noqa: E402

DATA = data_dir([])
FAKE = str(ROOT / "rewrite" / "check" / "fixtures" / "fake-openrct2")

MKSEQ = """trimmed_range content_bounds slug park_key edits_path load_edits pinned save_edits angle_weight
resolve_park write_script zoom_offset scale_views event_facts park_settings settings_changes event_change
park_settings_profiles write_park_settings playlist_data prepare companion_context changed_parks gallery_folders
gallery_copy build load_built read_store pull_edits merge_edits apply_live_edits playlist_name generation_values
apply_generation apply_props reorder_parks pull_props write_props update_plugin_store check_installable
register_generator write_playlists_list write_json_atomic live_build_paths live_build task_result_path
registered_playlist bake_live user_profile_files live_export live_import toml_string entry_file write_playlist_text
add_park_entry new_playlist_target registered_playlists forget_old_live task_failed import_downloads objects_notes
needs_import read_park_list add_one_park live_add draft_name live_new live_new_parks gallery_park_details
gallery_details live_copy install_companions install""".split()
IMPORT = """downloads download_name file_slug object_id load_owners save_owners installed_objects
gzipped park_facts known_hashes import_one name_parks toml_string write_playlist run install_loose""".split()
TARGETS = (["mksequence." + f for f in MKSEQ] + ["importparks." + f for f in IMPORT] +
           ["bakelive.describe", "bakelive.bake", "bundle.sha256", "bundle.export", "bundle.find_park",
            "bundle.safe_member", "bundle.import_bundle", "ridesurvey.survey", "ridesurvey.line", "ridesurvey.parks_of",
            "viewstability.same", "viewstability.close_ups"])
FS = {"mksequence." + f for f in """load_edits save_edits resolve_park write_script park_settings_profiles
write_park_settings playlist_data prepare changed_parks gallery_copy build load_built read_store pull_edits merge_edits
playlist_name apply_generation pull_props write_props update_plugin_store check_installable register_generator
write_playlists_list write_json_atomic live_build registered_playlist bake_live user_profile_files live_export
live_import entry_file write_playlist_text add_park_entry new_playlist_target registered_playlists forget_old_live
task_failed import_downloads needs_import read_park_list add_one_park live_add draft_name live_new live_new_parks
gallery_park_details gallery_details live_copy install_companions install gallery_folders""".split()} | \
     {"importparks." + f for f in """downloads load_owners save_owners installed_objects install_objects
park_facts known_hashes import_one name_parks write_playlist run install_loose""".split()} | \
     {"bakelive.bake", "bakelive.describe", "bundle.sha256", "bundle.export", "bundle.find_park", "bundle.import_bundle",
      "ridesurvey.survey", "ridesurvey.parks_of"}
MAX_PER_FN = 40
MAX_CASE_BYTES = 8 << 20
FILE_IGNORE = {"*generator.json": ["python", "script"], "*survey.json": ["seconds"]}
# The park cache is each implementation's own (pickles in the Python, keyed on its own code; names.json is shared): not compared, and a
# case that reads one runs the build that wrote it on the implementation under test (`pre`).
DROP_FILES = ["*.pkl", "*park-cache/code.txt", "cache/code.txt"]

PARKS = {
    "canary": "$DATA/parks/201022-rct2-collabo-canary_mines.park",
    "tin": "$DATA/zips/230116-rct2-lurker-tin_train.zip",
    "koi": "$DATA/zips/230118-rct2-xtreme97-the_koi_pond.zip",
    "ghillie": "$DATA/zips/220710-rct2-j_k-ghillie_dhu.zip",
}


def playlist(name, keys, extra=""):
    parks = "".join(f'\n[[park]]\nfile = "{PARKS[k]}"\n' for k in keys)
    return f'# a test playlist\nname = "{name}"\norder = "playlist"\npark_plugins = true\npark_scripts = true\n{extra}{parks}'


SMALL = playlist("Pipe Small", ["canary", "tin", "koi", "ghillie"],
                 'titles = "on"\n\n[views]\npan = "auto"\ntime_scale = 1.5  # slower\n')
TINY = playlist("Pipe Tiny", ["canary", "tin"], '\n[views]\nmotion = "static"\n')
VIEWS = {"version": 1, "parks": {"201022-rct2-collabo-canary_mines.park": {"arranged": True, "views": [
    {"x": 60, "y": 55, "z": 80, "zoom": 0, "rotation": 1, "hold": 9, "manual": True},
    {"x": 80.5, "y": 70, "z": 96, "zoom": -1, "rotation": 2, "hold": 6, "pan": 0.4}]}}}
EDIT = {"230116-rct2-lurker-tin_train.zip": {"views": [
    {"x": 8, "y": 9, "z": 64, "zoom": -1, "rotation": 0, "hold": 7, "manual": True},
    {"x": 12, "y": 10.5, "z": 64, "zoom": 0, "rotation": 3, "hold": 5}], "screen": [1920, 1080]},
    "201022-rct2-collabo-canary_mines.park": {"reset": True}}
STORE = {"RCTScreensaver": {"edits": EDIT, "playlistProps": {"Pipe Small": {
    "order": ["230118-rct2-xtreme97-the_koi_pond.zip", "201022-rct2-collabo-canary_mines.park"],
    "inertia": True, "changeHold": 3.0, "titleMusic": "ride", "use": {"220710-rct2-j_k-ghillie_dhu.zip": False}}},
    "settings": {"speed": 2}}}


def live_file(source, saved=2000):
    return json.dumps({"version": 1, "sequence": "Pipe Small", "saved": saved, "source": source, "edits": EDIT,
                       "props": {"titles": "off", "returnHold": 1.5, "order": ["230116-rct2-lurker-tin_train.zip"]}})


def fixtures(data):
    """Generated downloads for imports (fake RCT2 saves the fake openrct2 converts) in <data>/gen/pipe."""
    out = Path(data) / "gen" / "pipe"
    out.mkdir(parents=True, exist_ok=True)
    canary = Path(data) / "parks" / "201022-rct2-collabo-canary_mines.park"
    tin = Path(data) / "parks" / "230116-rct2-lurker-tin_train__Tin Train - Lurker.park"
    dat = bytes([1, 0, 0, 0]) + b"PIPEOBJ1" + bytes(range(64))

    def z(name, members):
        with zipfile.ZipFile(out / name, "w") as f:
            for m, b in members.items():
                f.writestr(zipfile.ZipInfo(m, (2024, 5, 1, 12, 0, 0)), b)
    z("200101-rct2-tester-old_save.zip", {"Old Save.sv6": b"SAVE:" + str(canary).encode(),
                                          "ObjData/PIPEOBJ1.DAT": dat, "readme.txt": b"install the object"})
    z("200202-rct2-tester-broken_save.zip", {"Broken.sv6": b"MISSING:ABCDEFGH,QRSTUVWX"})
    z("200303-rct2-tester-two_versions.zip", {"v1/Two.park": canary.read_bytes(), "v2/Two.park": tin.read_bytes(),
                                              "__MACOSX/._Two.park": b"junk", "logo.png": b"\x89PNG\r\n\x1a\n"})
    folder = out / "saves"
    folder.mkdir(exist_ok=True)
    (folder / "First.sv6").write_bytes(b"SAVE:" + str(canary).encode())
    (folder / "Second.sv6").write_bytes(b"SAVE:" + str(tin).encode())
    gal = out / "gallery"
    gal.mkdir(exist_ok=True)
    shutil.copy(canary, gal / "Canary copy.park")
    (gal / "not a park.park").write_bytes(b"nothing here")
    return out


def quiet(fn, *a, **kw):
    with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
        try:
            return fn(*a, **kw)
        except (Exception, SystemExit) as e:
            print(f"  scenario step {getattr(fn, '__name__', fn)}: {type(e).__name__}: {e}", file=sys.__stderr__)


def scenarios(rec):
    sys.path.insert(0, str(ROOT / "tools"))
    import mksequence, importparks, bakelive, bundle, ridesurvey, viewstability, livefile
    fx = fixtures(rec.data)
    print("  unit tests", file=sys.stderr)
    rec.unittests(None)
    r = rec.root
    fill = lambda s: s.replace("$DATA", str(rec.data))
    user = r / "user"
    user.mkdir()
    for d in ("copies", "new", "exp"):
        (r / d).mkdir()
    os.environ["RCT_SCREENSAVER_HOME"] = str(user / "screensaver")
    small, tiny = r / "small.toml", r / "tiny.toml"
    small.write_text(fill(SMALL), encoding="utf-8")
    tiny.write_text(fill(TINY), encoding="utf-8")
    (r / "small.views.json").write_text(json.dumps(VIEWS), encoding="utf-8")
    print("  builds", file=sys.stderr)
    quiet(mksequence.build, str(small), str(r / "out"), use_edits=True, cache_dir=str(r / "cache"), user_dir=str(user))
    quiet(mksequence.build, str(small), str(r / "out"), use_edits=True, cache_dir=str(r / "cache"), user_dir=str(user))
    quiet(mksequence.build, str(tiny), str(r / "out2"), layout="stock", overrides={"count": 4}, use_profiles=False)
    print("  install", file=sys.stderr)
    (user / "plugin.store.json").write_text(json.dumps(STORE), encoding="utf-8")
    pulled = quiet(mksequence.pull_edits, str(small), str(user / "plugin.store.json")) or []
    found, _ = quiet(mksequence.pull_props, str(small), str(user / "plugin.store.json")) or (False, [])
    res = quiet(mksequence.build, str(small), str(r / "out"), user_dir=str(user))
    if res:
        quiet(lambda: list(mksequence.install(res, str(user), pulled, True, found)))
    print("  live tasks", file=sys.stderr)
    os.makedirs(livefile.folder(str(user)), exist_ok=True)
    Path(livefile.path("Pipe Small", str(user))).write_text(live_file(str(small)), encoding="utf-8")
    quiet(mksequence.live_build, "Pipe Small", str(user))
    quiet(mksequence.live_build, "No Such Playlist", str(user))
    quiet(mksequence.live_copy, "Pipe Small", str(r / "copies" / "copy of small.toml"), str(user))
    quiet(mksequence.live_add, "Pipe Small", [str(fx / "gallery" / "Canary copy.park")], str(user))
    quiet(mksequence.live_add, "Pipe Small", [str(rec.data / "parks" / "201022-rct2-collabo-canary_mines.park")], str(user))
    quiet(mksequence.live_add, "Pipe Small", [str(fx / "saves" / "First.sv6")], str(user), FAKE)
    quiet(mksequence.live_new, str(fx / "gallery"), str(user))
    quiet(mksequence.live_new, str(fx / "saves"), str(user), FAKE)
    lst = r / "picked.txt"
    lst.write_text(f"{fx / 'gallery' / 'Canary copy.park'}\n{rec.data / 'zips' / '230116-rct2-lurker-tin_train.zip'}\n")
    quiet(mksequence.live_new_parks, mksequence.read_park_list(str(lst)), str(r / "new" / "Picked.toml"), str(user))
    lst2 = r / "gallery.txt"
    lst2.write_text("\n".join([str(fx / "gallery" / "Canary copy.park"), str(fx / "gallery" / "not a park.park"),
                               str(rec.data / "zips" / "230118-rct2-xtreme97-the_koi_pond.zip")]) + "\n")
    quiet(mksequence.gallery_details, str(lst2), str(user))
    quiet(mksequence.gallery_details, str(lst2), str(user))
    quiet(mksequence.live_export, "Pipe Small", str(r / "export.zip"), str(user))
    quiet(mksequence.live_import, str(r / "export.zip"), str(user))
    print("  bake, bundles, imports", file=sys.stderr)
    Path(livefile.path("Pipe Small", str(user))).write_text(live_file(str(small), 9000), encoding="utf-8")
    quiet(bakelive.bake, str(small), livefile.read(livefile.path("Pipe Small", str(user))), str(user))
    quiet(bundle.export, str(tiny), str(r / "tiny-bundle.zip"), True, str(r / "out2"), [])
    quiet(bundle.import_bundle, str(r / "tiny-bundle.zip"), str(rec.data / "parks"), str(r / "imp" / "playlists"),
          str(r / "imp" / "profiles"), str(r / "imp" / "parks"), str(r / "imp" / "build"))
    for i, paths in enumerate([[fx / "200101-rct2-tester-old_save.zip", fx / "200202-rct2-tester-broken_save.zip",
                                fx / "200303-rct2-tester-two_versions.zip"], [fx / "saves"],
                               [rec.data / "zips" / "230116-rct2-lurker-tin_train.zip"]]):
        quiet(importparks.run, [str(p) for p in paths], str(r / f"lib{i}"), FAKE, str(user), echo=lambda *a: None)
    quiet(importparks.run, [str(fx / "200101-rct2-tester-old_save.zip")], str(r / "lib0"), None, str(user), echo=lambda *a: None)
    print("  survey, stability", file=sys.stderr)
    for path, member in list(ridesurvey.parks_of([str(small)]))[:3]:
        quiet(ridesurvey.survey, path, member, dict(mksequence.VIEW_DEFAULTS), True)
    for argv in (["viewstability.py", str(tiny), "--runs", "2"],):
        old = sys.argv
        sys.argv = argv
        quiet(viewstability.main)
        sys.argv = old


def _mk(*args):
    return {"tool": "mksequence", "argv": list(args)}


_files_small = {"small.toml": SMALL, "small.views.json": json.dumps(VIEWS), "user/": "", "copies/": ""}
_files_tiny = {"tiny.toml": TINY, "user/": "", "user2/": "", "exp/": ""}
_install = _mk("$ROOT/small.toml", "-o", "$ROOT/out", "--install", "--user-dir", "$ROOT/user")
_store = {"write": {"user/plugin.store.json": json.dumps(STORE)}}
_live = {"write": {"user/screensaver/live/Pipe_Small.json": live_file("$ROOT/small.toml")}}

CLI = [
    {"id": "cli/build-small", "tool": "mksequence", "argv": ["$ROOT/small.toml", "-o", "$ROOT/out", "--route", "--animations"],
     "files": _files_small},
    {"id": "cli/build-tiny-stock", "tool": "mksequence", "argv": ["$ROOT/tiny.toml", "-o", "$ROOT/out", "--layout", "stock",
     "--set", "count=4", "--set", "pan=0.3", "--ignore-profiles", "--seed", "3"], "files": _files_tiny},
    {"id": "cli/build-cached", "tool": "mksequence", "argv": ["$ROOT/small.toml", "-o", "$ROOT/out", "--cache", "$ROOT/cache"],
     "files": _files_small, "pre": [_mk("$ROOT/small.toml", "-o", "$ROOT/out", "--cache", "$ROOT/cache", "--ignore-edits")]},
    {"id": "cli/live-build-cached", "tool": "mksequence", "argv": ["--live-build", "Pipe Small", "--user-dir", "$ROOT/user"],
     "files": _files_small, "setup": [_install],
     "pre": [_mk("--live-build", "Pipe Small", "--user-dir", "$ROOT/user"), _live]},
    {"id": "cli/build-missing", "tool": "mksequence", "argv": ["$ROOT/missing.toml", "-o", "$ROOT/out"]},
    {"id": "cli/build-bad-park", "tool": "mksequence", "argv": ["$ROOT/bad.toml", "-o", "$ROOT/out"],
     "files": {"bad.toml": 'name = "Bad"\n\n[[park]]\nfile = "nothing.park"\n\n[[park]]\nfile = "' + PARKS["canary"] + '"\n'}},
    {"id": "cli/install", "tool": "mksequence", "argv": _install["argv"] + ["--camera-log"], "files": _files_small,
     "setup": [_store]},
    {"id": "cli/install-again", "tool": "mksequence", "argv": _install["argv"] + ["--ignore-edits"], "files": _files_small,
     "setup": [_store, _install, _live]},
    {"id": "cli/install-built", "tool": "mksequence", "argv": ["--install-built", "$ROOT/out/Pipe Tiny.result.json",
     "--user-dir", "$ROOT/user"], "files": _files_tiny, "setup": [_mk("$ROOT/tiny.toml", "-o", "$ROOT/out")]},
    {"id": "cli/live-build", "tool": "mksequence", "argv": ["--live-build", "Pipe Small", "--user-dir", "$ROOT/user"],
     "files": _files_small, "setup": [_install, _live]},
    {"id": "cli/live-build-unknown", "tool": "mksequence", "argv": ["--live-build", "Nope", "--user-dir", "$ROOT/user"],
     "files": _files_small, "setup": [_install]},
    {"id": "cli/live-export", "tool": "mksequence", "argv": ["--live-export", "Pipe Tiny", "--to", "$ROOT/exp/tiny.zip",
     "--user-dir", "$ROOT/user"], "files": _files_tiny, "big_files": True,
     "setup": [_mk("$ROOT/tiny.toml", "-o", "$ROOT/out", "--install", "--user-dir", "$ROOT/user")]},
    {"id": "cli/live-import", "tool": "mksequence", "argv": ["--live-import", "$ROOT/exp/tiny.zip", "--user-dir", "$ROOT/user2"],
     "files": _files_tiny, "big_files": True,
     "setup": [_mk("$ROOT/tiny.toml", "-o", "$ROOT/out", "--install", "--user-dir", "$ROOT/user"),
               _mk("--live-export", "Pipe Tiny", "--to", "$ROOT/exp/tiny.zip", "--user-dir", "$ROOT/user")]},
    {"id": "cli/live-add", "tool": "mksequence", "argv": ["--live-add", "Pipe Tiny", "--park",
     "$DATA/gen/pipe/gallery/Canary copy.park", "--user-dir", "$ROOT/user"], "files": _files_tiny,
     "setup": [_mk("$ROOT/tiny.toml", "-o", "$ROOT/out", "--install", "--user-dir", "$ROOT/user")]},
    {"id": "cli/live-add-list", "tool": "mksequence", "argv": ["--live-add", "Pipe Tiny", "--park-list", "$ROOT/picked.txt",
     "--openrct2", FAKE, "--user-dir", "$ROOT/user"],
     "files": dict(_files_tiny, **{"picked.txt": "$DATA/gen/pipe/saves/First.sv6\n$DATA/parks/201022-rct2-collabo-canary_mines.park\n"
                                                 "$DATA/zips/230118-rct2-xtreme97-the_koi_pond.zip\n"}),
     "setup": [_mk("$ROOT/tiny.toml", "-o", "$ROOT/out", "--install", "--user-dir", "$ROOT/user")]},
    {"id": "cli/live-new", "tool": "mksequence", "files": {"user/": ""}, "argv": ["--live-new", "$DATA/gen/pipe/saves", "--openrct2", FAKE,
     "--user-dir", "$ROOT/user"]},
    {"id": "cli/live-new-gallery", "tool": "mksequence", "files": {"user/": ""}, "argv": ["--live-new", "$DATA/gen/pipe/gallery", "--user-dir", "$ROOT/user"]},
    {"id": "cli/live-new-parks", "tool": "mksequence", "argv": ["--live-new-parks", "$ROOT/picked.txt", "--to",
     "$ROOT/lists/Picked.toml", "--user-dir", "$ROOT/user"],
     "files": {"user/": "", "lists/": "", "picked.txt": "$DATA/gen/pipe/gallery/Canary copy.park\n$DATA/zips/230116-rct2-lurker-tin_train.zip\n"}},
    {"id": "cli/gallery-details", "tool": "mksequence", "argv": ["--gallery-details", "$ROOT/list.txt", "--user-dir", "$ROOT/user"],
     "files": {"user/": "", "list.txt": "$DATA/gen/pipe/gallery/Canary copy.park\n$DATA/gen/pipe/gallery/not a park.park\n"
                           "$DATA/zips/230118-rct2-xtreme97-the_koi_pond.zip\n$DATA/zips/220710-rct2-j_k-ghillie_dhu.zip\n"}},
    {"id": "cli/live-copy", "tool": "mksequence", "argv": ["--live-copy", "Pipe Small", "--to", "$ROOT/copies/Mine.toml",
     "--user-dir", "$ROOT/user"], "files": _files_small, "setup": [_install, _live]},
    {"id": "cli/importparks", "tool": "importparks", "files": {"user/": ""}, "argv": ["$DATA/gen/pipe/200101-rct2-tester-old_save.zip",
     "$DATA/gen/pipe/200202-rct2-tester-broken_save.zip", "$DATA/gen/pipe/200303-rct2-tester-two_versions.zip",
     "$DATA/zips/230116-rct2-lurker-tin_train.zip", "-o", "$ROOT/lib", "--openrct2", FAKE, "--user-dir", "$ROOT/user",
     "--name", "Imported Test"]},
    {"id": "cli/importparks-again", "tool": "importparks", "files": {"user/": ""}, "argv": ["$DATA/gen/pipe/saves", "$DATA/gen/pipe/200101-rct2-tester-old_save.zip",
     "-o", "$ROOT/lib", "--openrct2", FAKE, "--user-dir", "$ROOT/user", "--each"],
     "setup": [{"tool": "importparks", "argv": ["$DATA/gen/pipe/200101-rct2-tester-old_save.zip", "-o", "$ROOT/lib",
                "--openrct2", FAKE, "--user-dir", "$ROOT/user"]}]},
    {"id": "cli/importparks-no-openrct2", "tool": "importparks", "files": {"user/": ""}, "argv": ["$DATA/gen/pipe/saves", "-o", "$ROOT/lib",
     "--user-dir", "$ROOT/user"]},
    {"id": "cli/bakelive", "tool": "bakelive", "argv": ["--user-dir", "$ROOT/user"], "files": _files_small,
     "setup": [_install, _live]},
    {"id": "cli/bakelive-list", "tool": "bakelive", "argv": ["--list", "--user-dir", "$ROOT/user"], "files": _files_small,
     "setup": [_install, _live]},
    {"id": "cli/bundle-export", "tool": "bundle", "argv": ["export", "$ROOT/tiny.toml", "$ROOT/b.zip", "--parks", "--build",
     "$ROOT/out"], "files": _files_tiny, "big_files": True, "setup": [_mk("$ROOT/tiny.toml", "-o", "$ROOT/out")]},
    {"id": "cli/bundle-import", "tool": "bundle", "argv": ["import", "$ROOT/b.zip", "--park-dir", "$DATA/parks",
     "--playlists", "$ROOT/i/playlists", "--profiles", "$ROOT/i/profiles", "--parks-to", "$ROOT/i/parks",
     "--build-to", "$ROOT/i/build", "--json", "$ROOT/i/result.json"], "files": _files_tiny, "big_files": True,
     "setup": [_mk("$ROOT/tiny.toml", "-o", "$ROOT/out"),
               {"tool": "bundle", "argv": ["export", "$ROOT/tiny.toml", "$ROOT/b.zip", "--build", "$ROOT/out"]}]},
    {"id": "cli/ridesurvey", "tool": "ridesurvey", "argv": ["$ROOT/small.toml", "-o", "$ROOT/survey.txt"],
     "files": _files_small},
    {"id": "cli/ridesurvey-nofill", "tool": "ridesurvey", "argv": ["$DATA/zips/220710-rct2-j_k-ghillie_dhu.zip",
     "$DATA/parks/201022-rct2-collabo-canary_mines.park", "-o", "$ROOT/survey.txt", "--no-fill", "--set", "ride_run=12"]},
    {"id": "cli/viewstability", "tool": "viewstability", "argv": ["$ROOT/tiny.toml", "--runs", "3", "--jitter", "0.1"],
     "files": _files_tiny},
]
