"""Call suite `img` (batch D): the image generators tools/mkicons.py, tools/mkframe.py and tools/mkmenuicon.py.

The command lines are the real test: every PNG they write is compared by its pixels (canonical form, with the image
tolerance in calls.py: each channel within 2, or at most 0.05% of channel values further off). The call cases (the
first few calls of each shape and shading function, small arguments only) help find where a difference starts.
mkmenuicon reads the engine's palette from src/openrct2/drawing/ImageImporter.h: the cases use a generated one."""
import random, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]

ICONS = ["mirror", "gear", "circle", "sun", "moon", "cycle", "pencil", "arc", "head", "turn_arrow", "undo_arrow",
         "magnifier", "padlock", "sparkle", "events_lock", "trash", "target", "frame_icon", "map_icon", "pin",
         "bookmark_plus", "clock_back", "copy_icon", "paste_icon", "floppy", "tray", "reset_view", "inside_poly",
         "near_line", "inside_ellipse", "hit", "bbox", "sizes"]
FRAME = ["ramp", "lattice", "noise", "fbm", "_mix", "aero_colours", "periodic_noise", "_slubs"]  # (the moulding's
# functions read the module's current `style`, which a call case cannot carry: the command line covers them)
MENU = ["rect", "layers", "palette", "nearest", "runs", "trim", "bbox", "header"]
TARGETS = ["mkicons." + f for f in ICONS] + ["mkframe." + f for f in FRAME] + ["mkmenuicon." + f for f in MENU]
FS = {"mkmenuicon.palette"}
MAX_PER_FN = 12
MAX_CASE_BYTES = 100_000


def image_importer(seed=5):
    rnd = random.Random(seed)
    rows = ",\n".join("        { %d, %d, %d, 255 }" % (rnd.randint(0, 255), rnd.randint(0, 255), rnd.randint(0, 255))
                      for _ in range(256))
    return ("#pragma once\n// generated for the rewrite's check: not OpenRCT2's palette\nnamespace OpenRCT2::Drawing\n{\n"
            "    static constexpr BGRAColour StandardPalette[256] = {\n" + rows + "\n    };\n}\n")


def scenarios(rec):
    sys.path.insert(0, str(ROOT / "tools"))
    import mkicons, mkframe, mkmenuicon
    engine = rec.root / "engine"
    (engine / "src/openrct2/drawing").mkdir(parents=True)
    (engine / "src/openrct2/drawing/ImageImporter.h").write_text(image_importer(), encoding="utf-8")
    (engine / "src/openrct2-ui/screensaver").mkdir(parents=True)
    old = sys.argv
    try:
        sys.argv = ["mkmenuicon.py", "--engine", str(engine)]
        mkmenuicon.main()
        for name, shapes in mkicons.ICONS.items():
            mkicons.render(shapes, 20)
        (rec.root / "frame").mkdir()
        mkframe.velvets(str(rec.root / "frame"))
        mkframe.styles2(str(rec.root / "frame"))
    finally:
        sys.argv = old


CLI = [
    {"id": "cli:mkmenuicon/preview", "tool": "mkmenuicon", "argv": ["--engine", "$ROOT/engine", "--preview", "$ROOT/menu.png"],
     "files": {"engine/src/openrct2/drawing/ImageImporter.h": image_importer(), "engine/src/openrct2-ui/screensaver/": ""}},
    {"id": "cli:mkmenuicon/other", "tool": "mkmenuicon", "argv": ["--engine", "$ROOT/e2"],
     "files": {"e2/src/openrct2/drawing/ImageImporter.h": image_importer(9), "e2/src/openrct2-ui/screensaver/": ""}},
    {"id": "cli:mkicons/all", "tool": "mkicons", "argv": ["--out", "$ROOT/icons"]},
    {"id": "cli:mkframe/all", "tool": "mkframe", "argv": ["--out", "$ROOT/icons", "--preview", "$ROOT/frame.png"]},
]
