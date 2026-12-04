"""Call suite `data` (batch 1, group A): tomlwrite, userdata, livefile, profiles, companions, nedesigns,
cameralog and the rest of parkinfo (names, downloads, saving). Scenarios: every unit test in tools/tests, a
full build of the 21 test parks (playlists/all.toml in the data folder), and generated inputs below."""
import io, json, os, random, shutil, struct, sys, tomllib, zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]

TARGETS = [
    "tomlwrite.dumps", "tomlwrite.patch",
    "userdata.openrct2_dir", "userdata.home", "userdata.playlists", "userdata.parks", "userdata.clear_build",
    "livefile.folder", "livefile.file_name", "livefile.path", "livefile.baked_path", "livefile.read",
    "livefile.baked_until", "livefile.mark_baked", "livefile.same_file", "livefile.for_playlist", "livefile.summary",
    "livefile.list_all",
    "profiles.tiles", "profiles.load", "profiles.read_folder", "profiles.definitions", "profiles.find",
    "profiles.companion_settings", "profiles.apply", "profiles.change_data", "profiles.slug", "profiles.new_stem",
    "profiles.change",
    "companions.is_junk", "companions.find", "companions.is_utility", "companions.metadata", "companions.version_key",
    "companions.storage_keys", "companions.has_data", "companions.advancedtrack_live", "companions.advancedtrack_has_live",
    "companions.library", "companions.complete", "companions.show_action", "companions.animator_spots",
    "companions.advancedtrack_spots", "companions.animationservice_ticks", "companions.animationservice_spots",
    "companions.levis_delay", "companions.levis_spots", "companions.merge_spots", "companions.centre",
    "companions.animation_spots", "companions.box", "companions.find_show", "companions.slug", "companions.build",
    "nedesigns.norm", "nedesigns.suffixes", "nedesigns.match", "nedesigns.entry",
    "parkinfo.fnv1a", "parkinfo.save", "parkinfo.parkobj_json", "parkinfo.is_junk", "parkinfo.latest",
    "parkinfo.read_park_bytes", "parkinfo.clean_name", "parkinfo.is_placeholder", "parkinfo.alnum",
    "parkinfo.slug_parts", "parkinfo.title_case", "parkinfo.archive_title", "parkinfo.icon_title",
    "parkinfo.fallback_name", "parkinfo.download_authors", "parkinfo.display_name", "parkinfo.park_entry",
    "parkinfo.scan_folder",
    "cameralog.values", "cameralog.read", "cameralog.analyse", "cameralog.triggers", "cameralog.period",
]
FS = {"userdata.clear_build", "livefile.read", "livefile.baked_until", "livefile.mark_baked", "livefile.same_file",
      "livefile.for_playlist", "livefile.list_all", "profiles.load", "profiles.read_folder", "profiles.change",
      "companions.build", "parkinfo.read_park_bytes", "parkinfo.fallback_name", "parkinfo.park_entry",
      "parkinfo.scan_folder", "parkinfo.display_name", "parkinfo.download_authors", "cameralog.read",
      "cameralog.triggers", "companions.find", "companions.library"}
MAX_PER_FN = 60


def toml_variants(text):
    """Edits a settings page could make: a value changed, a key added and removed, a table added."""
    data = tomllib.loads(text)
    out = [data]
    rnd = random.Random(len(text))
    d = json.loads(json.dumps(data))
    for k, v in list(d.items()):
        if isinstance(v, bool):
            d[k] = not v
        elif isinstance(v, (int, float)):
            d[k] = v * 2 + 1
        elif isinstance(v, str):
            d[k] = v + " (edited)"
    out.append(d)
    d = json.loads(json.dumps(data))
    d["added_key"] = 3.5
    d.setdefault("views", {})["zoom_min"] = -1
    d["views"]["new_list"] = [1, 2, "x"]
    out.append(d)
    d = json.loads(json.dumps(data))
    for k in list(d)[: max(1, len(d) // 3)]:
        if rnd.random() < 0.7:
            del d[k]
    out.append(d)
    d = json.loads(json.dumps(data))
    d.setdefault("park", []).append({"file": "new park.park", "name": 'A "quoted" name\\', "views": {"pan": 0.5}})
    if len(d["park"]) > 1:
        d["park"][0] = dict(d["park"][0], use=False)
        d["park"].insert(0, d["park"].pop())
    out.append(d)
    return out


def ne_names(rnd):
    sys.path.insert(0, str(ROOT / "tools"))
    import nedesigns
    parks = nedesigns.catalogue()[0]
    names = []
    for p in rnd.sample(parks, 120):
        day = (p.get("released") or "2020-01-01").replace("-", "")[2:]
        builders = "-".join(b[0].lower().replace(" ", "_") for b in p["builders"][:3])
        game = rnd.choice(["rct2", "orct2", "rct2ww", "rct2wwtt"])
        stub = p["stub"].replace("-", "_")
        names.append(f"{day}-{game}-{builders}-{stub}.zip")
        if rnd.random() < 0.3:
            names.append(f"{p['stub']}-{p['id']}.zip")
        if rnd.random() < 0.2:
            names.append(f"{day}-{game}-{builders}-{stub}_2")
    names += ["random_park.zip", "My Park.park", "991231-rct2-nobody-unknown_place.zip", "200101-rct2-x.zip",
              "Fantasy-3-6294", "201022-rct2-collabo-canary_mines.park", "notadate-rct2-a-b.zip"]
    return names


def camera_log(rnd, n_parks=3, views=6, triggers=True):
    lines, t = [], 0
    parks = ["Tin Train", "Ghillie Dhu", "Sonnental", "Koi Pond"][:n_parks]
    for loop in range(2):
        for p, name in enumerate(parks):
            lines.append(f"[RCT Screensaver] park {p + 1}/{len(parks)}: {name}")
            tick = rnd.randint(0, 50)
            for v in range(views):
                hold = rnd.randint(3000, 12000)
                flags = (" panned" if v and rnd.random() < 0.7 else "") + (" overview" if v == 0 else "")
                lines.append(f"\x1b[32m'[RCT Screensaver] camera {t} view park={p} view={v + 1} hold={hold}{flags} | {name}'\x1b[0m")
                if rnd.random() < 0.15:
                    lines.append("[RCT Screensaver] holding view" if rnd.random() < 0.5 else "[RCT Screensaver] released view")
                if rnd.random() < 0.2:
                    lines.append(f"[RCT Screensaver] camera {t + 10} plan cut")
                else:
                    zoom = rnd.randint(-2, 1)
                    extra = f" out={zoom + 1}" if rnd.random() < 0.2 else ""
                    lines.append(f"[RCT Screensaver] camera {t + 10} plan speed={rnd.randint(50, 700)} travel=z{zoom} "
                                 f"tol={rnd.choice([300, 400, 500, ''])}{extra}".replace("tol= ", "").rstrip("="))
                if rnd.random() < 0.5:
                    lines.append(f"[RCT Screensaver] camera {t + rnd.randint(0, 2500)} change rotation 1->2")
                move = t + rnd.randint(500, hold - 1000)
                if rnd.random() < 0.85:
                    lines.append(f"[RCT Screensaver] camera {move} move")
                    stop = move + rnd.randint(200, max(300, hold - (move - t)))
                    if rnd.random() < 0.9:
                        lines.append(f"[RCT Screensaver] camera {stop} stop peak={rnd.randint(100, 900)} ticks={rnd.randint(10, 400)}")
                        if rnd.random() < 0.4:
                            lines.append(f"[RCT Screensaver] camera {stop + rnd.randint(0, 1500)} change zoom 0->1")
                if triggers and rnd.random() < 0.4:
                    tick += rnd.choice([310, 810, 1120])
                    lines.append(f"[RCT Screensaver] camera {t + 5} trigger tick={tick} | Anim{rnd.randint(1, 2)} | {name}")
                lines.append("unrelated engine line")
                t += hold
    return "\n".join(lines) + "\n"


def make_downloads(root, rnd, data):
    """Fake downloads in the scratch folder: zips and folders with junk, logos, saves and loose objects."""
    dl = root / "downloads"
    dl.mkdir()
    small = sorted((data / "parks").glob("*canary*"))[0].read_bytes()
    with zipfile.ZipFile(dl / "230101-rct2-someone-workbench_2023.zip", "w") as z:
        z.writestr("Workbench 2023.park", small)
        z.writestr("Farewell, For Worse Until Someday Logo.png", b"\x89PNG fake")
        z.writestr("__MACOSX/._Workbench 2023.park", b"junk")
    with zipfile.ZipFile(dl / "220202-rct2-a_b-c_d-[nedc6]_the_grand_tour-2.zip", "w") as z:
        z.writestr("folder/The Grand Tour.park", small)
        z.writestr("folder/old/The Grand Tour v1.park", small[:-10] + b"0123456789")
        z.writestr("objects/thing.parkobj", b"PK fake")
    with zipfile.ZipFile(dl / "legacy-save.zip", "w") as z:
        z.writestr("Old Park.sv6", b"\x00" * 64)
    with zipfile.ZipFile(dl / "empty.zip", "w") as z:
        z.writestr("readme.txt", "nothing here")
    (dl / "broken.zip").write_bytes(b"PK\x03\x04 not really")
    (dl / "unpacked_park_folder").mkdir()
    (dl / "unpacked_park_folder" / "Park.park").write_bytes(small)
    (dl / "unpacked_park_folder" / "icon.png").write_bytes(b"x")
    (dl / "unpacked_park_folder" / "._Park.park").write_bytes(b"junk")
    (dl / "save.sv6").write_bytes(b"\x01" * 32)
    (dl / "obj.dat").write_bytes(b"\x02" * 32)
    (dl / "notes.txt").write_text("hi")
    (dl / "201022-rct2-collabo-canary_mines.park").write_bytes(small)
    return dl


def fake_storage(rnd):
    """Storage for the companions the test parks lack: AdvancedTrack, AnimationService, RCTAnimator."""
    track = {(rnd.randint(0, 60), rnd.randint(0, 60), rnd.randint(0, 5)) for _ in range(300)}
    tl = sorted(track)
    adv = {"ParkData": {"rides": []}}
    for ride in range(6):
        feats = []
        for _ in range(rnd.randint(0, 4)):
            x, y, r = rnd.choice(tl) if rnd.random() < 0.6 else (rnd.randint(0, 60), rnd.randint(0, 60), ride)
            feats.append({"type": rnd.choice([1, 1, 2]), "startX": x if rnd.random() < 0.9 else None, "startY": y,
                          "startZ": rnd.randint(0, 400), "endZ": rnd.randint(0, 400), "speed": rnd.choice([0, 50, 100, 250, None]),
                          "affectedTiles": [{"x": x + i, "y": y} for i in range(rnd.randint(0, 3))] + [{"x": -1, "y": 0}],
                          "trigger": {"x": x, "y": y} if rnd.random() < 0.5 else None})
        adv["ParkData"]["rides"].append({"rideId": rnd.choice([ride, r]) if feats else ride, "features": feats})
    anims = [{"name": f"a{i}", "numLoops": rnd.choice([0, 1, 3, -1, "x"]), "tickInterval": rnd.choice([1, 2, 5, None]),
              "animationFrames": [{"index": rnd.randint(0, 20), "maxIndex": rnd.choice([None, 0, 25])} for _ in range(rnd.randint(0, 4))]}
             for i in range(5)]
    trig = []
    for i in range(6):
        sensors = []
        for _ in range(rnd.randint(1, 3)):
            x, y = rnd.randint(0, 2000), rnd.randint(0, 2000)
            lo = {"x": x, "y": y, "z": rnd.randint(0, 300)}
            hi = {"x": x + rnd.randint(0, 200), "y": y + rnd.randint(0, 200)}
            if rnd.random() < 0.7:
                hi["z"] = lo["z"] + 64
            sensors.append({"minPosition": lo, "maxPosition": hi if rnd.random() < 0.9 else None,
                            "rideId": rnd.choice([1, 2, 65535, None]), "entities": rnd.choice([[], [5, 9], ["x"]])})
        trig.append({"name": rnd.choice([f"t{i}", None]), "targetAnimations": rnd.sample([f"a{k}" for k in range(7)], 2),
                     "sensors": sensors})
    ase = {"animations": anims, "triggers": trig}
    levis = {"Animations": []}
    for i in range(5):
        frames = [{"Delay": rnd.choice(["10", "0", "x", None, "-3", 25]),
                   "Elements": [{"TileX": rnd.randint(0, 60), "TileY": rnd.randint(0, 60),
                                 "ElementHeight": rnd.choice([10, 14, None])} for _ in range(rnd.randint(0, 3))],
                   "Cars": [{"CarRide": rnd.choice([2, 3]), "CarTrain": rnd.choice([0, 1, 2])} for _ in range(rnd.randint(0, 2))]}
                  for _ in range(rnd.randint(1, 4))]
        trigs = [{"Type": "carOnTrack", "CarOnTrackX": rnd.randint(0, 1900), "CarOnTrackY": rnd.randint(0, 1900),
                  "CarOnTrackZ": rnd.randint(0, 300), "CarOnTrackRide": rnd.choice([1, 2]),
                  "FramesToPlay": rnd.choice([None, 0, 2, 7])}] if rnd.random() < 0.7 else [{"Type": "other"}]
        levis["Animations"].append({"Name": rnd.choice([f"L{i}", None]), "Active": rnd.choice([True, False, None]),
                                    "Frames": frames, "Triggers": trigs})
    return track, {"Oli414.AdvancedTrack": adv, "AnimationService": ase, "Levis.Animations": {"animations": levis}}


FAKE_CODE = {
    "AdvancedTrack": 'registerPlugin({ name: "AdvancedTrack", version: "1.3.6", authors: ["Oli414"], type: "remote", '
                     'licence: "MIT", main: main }); park.getParkStorage("Oli414.AdvancedTrack");',
    "AnimationService Spacek": 'registerPlugin({name: "AnimationService Spacek", version: "0.2", type: "local", main: m});',
    "RCTAnimator Runtime": "registerPlugin({ name: 'RCTAnimator Runtime', version: '1.0.0-beta', type: 'remote', main });",
}


def tryit(f, *a):
    try:
        return f(*a)
    except Exception:
        return None


def scenarios(rec):
    sys.path.insert(0, str(ROOT / "tools"))
    rnd = random.Random(20261204)
    import tomlwrite, nedesigns, parkinfo, companions, profiles, cameralog, userdata, livefile, mksequence
    rec.unittests(None)
    # tomlwrite over every playlist and profile, edited
    texts = sorted((ROOT / "playlists").glob("*.toml")) + sorted((ROOT / "parks").glob("*.toml")) + \
        sorted((rec.data / "playlists").glob("*.toml"))
    for p in texts:
        text = p.read_text(encoding="utf-8")
        for d in toml_variants(text):
            tomlwrite.dumps(d)
            try:
                tomlwrite.patch(text, d)
            except Exception:
                pass
    # nedesigns
    for n in ne_names(rnd):
        nedesigns.match(n)
        nedesigns.match(n, rnd.choice([None, "Canary Mines", "Workbench"]))
        parkinfo.slug_parts(n)
        parkinfo.slug_parts(n, rnd.choice(["The Park.park", n]))
        parkinfo.archive_title(n)
    for s in ["Ünïcödé & Sons @ Park", "", "A-b_c d", "Café Ölmühle (2020)", "[NEDC6] Gaudi Gardens"]:
        nedesigns.norm(s)
        nedesigns.suffixes(s)
        parkinfo.clean_name(s)
        parkinfo.is_placeholder(s)
        parkinfo.title_case(s.lower())
        parkinfo.alnum(s)
    for s in ["workbench 2023", "untitled", "blank", "abc123", "x", "park of the year ii", "the rise of xi's iv",
              "a tale of two cities", "vi"]:
        parkinfo.is_placeholder(s)
        parkinfo.title_case(s)
    parkinfo.icon_title(["a/Farewell_Logo.png", "icon.jpg", "Big Icons.gif", "logo.txt"])
    # parkinfo downloads and saves
    dl = make_downloads(rec.root, rnd, rec.data)
    for p in sorted(dl.iterdir()):
        tryit(parkinfo.park_entry, str(p))
        tryit(parkinfo.fallback_name, str(p))
        tryit(parkinfo.fallback_name, str(p), "Park.park", ["Thing Logo.png"])
        tryit(parkinfo.read_park_bytes, str(p))
    parkinfo.scan_folder(str(dl))
    for f in sorted((rec.data / "zips").glob("*.zip")) + sorted((rec.data / "parks").glob("*.park")):
        if "__" in f.name:
            continue
        member, data = parkinfo.read_park_bytes(str(f))
        parkinfo.park_entry(str(f))
        hdr, chunks, body = parkinfo.load(data)
        saved = parkinfo.parse_park(parkinfo.chunk_reader(chunks, body, 6), hdr["target"])["name"]
        parkinfo.display_name(saved, str(f), member)
        parkinfo.download_authors(str(f), member, saved)
        if f.stat().st_size < 4_000_000:
            parkinfo.fnv1a(body[:100000])
            parkinfo.save(data, {})
            parkinfo.save(data, {0x20: struct.pack("<iiBB", 100, 200, 1, 2) + body[chunks[0x20][0] + 10:chunks[0x20][0] + chunks[0x20][1]]} if 0x20 in chunks else {})
        r = parkinfo.chunk_reader(chunks, body, 0x80)
        if r:
            for ident, _, _, blob in parkinfo.packed_spans(r)[:3]:
                if blob[:2] == b"PK":
                    parkinfo.parkobj_json(blob)
    parkinfo.scan_folder(str(rec.data / "zips"))
    # userdata.clear_build
    b = rec.root / "buildclear"
    for rel in ("live/a.json", "x/y.park", "z.json", "live/sub/b"):
        (b / rel).parent.mkdir(parents=True, exist_ok=True)
        (b / rel).write_text("x")
    userdata.clear_build(str(b))
    userdata.clear_build(str(rec.root / "missing"))
    # profiles over the shipped folder
    profs = profiles.load(str(ROOT / "parks"), user=False)
    profiles.definitions(profs)
    for stem in ("gardens-of-light", "constellations", "sambhavas-rest"):
        profiles.new_stem(stem.replace("-", " ").title(), set(profs))
    # cameralog
    logs = rec.root / "logs"
    logs.mkdir()
    for i in range(4):
        p = logs / f"cam{i}.log"
        p.write_text(camera_log(rnd, n_parks=1 + i % 3, views=4 + i), encoding="utf-8")
        views = cameralog.read(str(p))
        import argparse
        for ch, ah, tol, step in ((2.0, 1.0, 500.0, 100.0), (3.0, 0.5, 300.0, 50.0)):
            cameralog.analyse(json.loads(json.dumps(views)), argparse.Namespace(
                change_hold=ch, arrive_hold=ah, tolerance=tol, tolerance_step=step, all=False, triggers=False))
        cameralog.triggers(str(p))
    # Companions the test parks lack, on generated storage
    for k in range(6):
        track, storage = fake_storage(random.Random(k))
        found = [(n.replace(" ", "") + ".js", c) for n, c in FAKE_CODE.items()]
        for label, code in found:
            meta = companions.metadata(code, label)
            companions.storage_keys(code, meta["name"])
        companions.advancedtrack_has_live(storage["Oli414.AdvancedTrack"], track)
        companions.advancedtrack_spots(storage["Oli414.AdvancedTrack"], track)
        companions.animationservice_spots(storage["AnimationService"])
        companions.levis_spots(storage["Levis.Animations"])
        companions.animation_spots(found, storage, "Fake", track, limit=[None, 2][k % 2],
                                   overrides={"L1": {"off": True}, "t2": {"hold": 7, "z": 40, "cue": {"follow": False}},
                                              "lift (ride 2)": {"off": False, "cue": False}} if k % 3 == 0 else None, report=[])
        for v in ["1.0.0", "1.2", "0.0.1-beta", "2", "1.10.0", "x"]:
            companions.version_key(v)
        companions.library([{"file": str(rec.data / "zips" / z.name)} for z in sorted((rec.data / "zips").glob("*.zip"))[:3]], "/")
    # The full build: profiles, companions, live file, names, NE matches on the 21 parks
    out = rec.root / "out"
    mksequence.build(str(rec.data / "playlists" / "all.toml"), str(out))


def cli_cases():
    rnd = random.Random(7)
    data = Path(os.environ.get("RCT_REWRITE_DATA") or Path.home() / "rct-rewrite-data")
    cases = []
    tomls = [p.relative_to(ROOT).as_posix() for p in sorted((ROOT / "playlists").glob("*.toml")) + sorted((ROOT / "parks").glob("*.toml"))]
    cases.append({"id": "cli:tomlwrite/check", "tool": "tomlwrite", "argv": ["--check"] + ["$REPO/" + t for t in tomls]})
    cases.append({"id": "cli:tomlwrite/usage", "tool": "tomlwrite", "argv": [], "compare": {"stdout": False}})
    cases.append({"id": "cli:nedesigns/names", "tool": "nedesigns", "argv": ne_names(rnd)[:60]})
    cases.append({"id": "cli:nedesigns/zips", "tool": "nedesigns",
                  "argv": [str(p) for p in sorted((data / "zips").glob("*.zip"))] + [str(p) for p in sorted((data / "parks").glob("*.park"))]})
    for i, small in enumerate(["canary", "orbis", "tin_train"]):
        f = sorted(list((data / "parks").glob(f"*{small}*")) + list((data / "zips").glob(f"*{small}*")))[0]
        cases.append({"id": f"cli:parkinfo/{small}", "tool": "parkinfo", "argv": [str(f)]})
    for i in range(6):
        log = camera_log(random.Random(100 + i), n_parks=1 + i % 3, views=3 + i, triggers=i % 2 == 0)
        argv = ["$ROOT/game.log"] + [["--all"], [], ["--triggers"], ["--change-hold", "3", "--arrive-hold", "0.5"],
                                     ["--tolerance", "300", "--tolerance-step", "50"], ["--all", "--triggers"]][i]
        cases.append({"id": f"cli:cameralog/{i}", "tool": "cameralog", "argv": argv, "files": {"game.log": log}})
    cases.append({"id": "cli:cameralog/empty", "tool": "cameralog", "argv": ["$ROOT/game.log"], "files": {"game.log": "nothing\n"}})
    return cases


CLI = cli_cases()
