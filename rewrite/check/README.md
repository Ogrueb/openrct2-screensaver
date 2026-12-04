# The rewrite pilot's check

Judges a rewrite only by its answers: a driver (protocol in `protocol.md`) is run over every case of a
suite and each answer is compared with the Python oracle's cached answer.

| File | What it is |
| --- | --- |
| `protocol.md` | The driver interface: requests, answers, what is compared. The only file a worker gets about the output. |
| `run.py` | The runner: `--fill` asks the oracle and caches its answers; `--driver` judges a driver against the cache. |
| `oracle.py` | A driver of the same protocol that answers with `tools/unzstd.py` and `tools/parkinfo.py`. |
| `gen.py` | Writes the generated inputs (zstd frames, .park variants) from the real parks. Needs `zstandard`. |
| `common.py` | The data folder and the case list. |

## Data folder

Everything private lives outside the repository, in `~/rct-rewrite-data` (or `--data DIR`, or
`RCT_REWRITE_DATA`); the runner refuses a folder inside the repository.

- `parks/`: real `.park` files, copied in from the owner's library (never committed).
- `gen/zstd/`, `gen/park/`: what `gen.py` writes.
- `cache/<suite>/`: the oracle's answers, one file per case, keyed by case id and the input's SHA-256. A case
  is asked again when its input changes or with `--refresh`. Workers may not read it.
- `cache/<suite>/excluded.json`: cases left out, with the reason.

## Set-up and use

    python3 -m venv ~/rct-rewrite-venv && ~/rct-rewrite-venv/bin/pip install zstandard
    ~/rct-rewrite-venv/bin/python rewrite/check/gen.py
    python3 rewrite/check/run.py --suite zstd --fill        # 45 s here
    python3 rewrite/check/run.py --suite park --fill        # 60 s here
    python3 rewrite/check/run.py --suite zstd --driver "python3 rewrite/check/oracle.py"   # the oracle against its cache

## Suites (pilot p1-leaf, 2026-12-04)

- `zstd` (100 cases): the decompressed bodies of the 21 test parks (the six smallest at levels -5, 1, 3
  and 19, the rest at 3); synthetic frames for each block and table type (empty, one byte, text, zeros,
  random, streamed blocks, several frames, skippable frames, checksum, no content size, long-distance
  matching, level 22, a small window); corrupted frames (20 truncations, 20 one-bit flips, bad magic,
  reserved bit, a dictionary frame, trailing bytes). The Python decoder accepts most flips with altered
  output and rejects the rest; both are compared.
- `park` (252 cases): seven operations on each of 21 real parks (gzip, target versions 13 to 63) and 15
  variants (zstd and uncompressed bodies, chunks dropped from the table, six truncations, bad magic,
  garbage, an empty file).

## Suite `spots` (pilot p2, 2026-12-04)

231 cases: the 21 test parks under 11 option variants (`SPOT_VARIANTS` in `common.py`: the defaults, the three other
rotation modes, `aim = "visible"` with `hide_own` and `hide_weighted`, map-anchored grids with cell falloff and a tie
margin, still track and per-object large scenery, no frame fill, angle weights with other zoom and budget values,
and a smaller window with other fill thresholds). The oracle (`op_spots`) runs `resolve_park`'s prefix and
`spot_pool`, then `spot_views` with `district_views` and `tower_views` off and `spot_holds` replaced, to read the
hold scores; the picks' `why` is read unrounded. Filling takes 8 min here. A case's cache key includes its
options' digest, so a changed variant is asked again.

Comparison is `judge_spots` in `run.py` (protocol.md "Suite spots"): 1% relative on float values, candidates
matched by spot in any order, threshold-borderline candidates forgiven, a near-tie pick (lead ≤ 1.01) passing.
Tested with a mutant driver serving the cache back: shuffled candidate order and 1e-9 noise pass (42/42 cases);
scores 5% off and a dropped pick fail (0/42).

## Call suites (the full rewrite, 2026-12-04)

`record.py --suite NAME` runs `suites/NAME.py`'s scenarios on the Python with its target functions wrapped and its
command-line cases, writing the cases to `<data>/calls/NAME/` and the answers to `<data>/cache/NAME/`. `calls.py`
judges a port (`--driver` for calls, `--cli` for command lines; protocol.md "Call suites"). `calldriver.py` and
`pycli.py` are the Python behind the same interfaces, for testing a suite (it must pass against itself).
`tagged.py` holds the value encoding and the comparison.

    python3 rewrite/check/record.py --suite data                       # 2 min
    python3 rewrite/check/calls.py --suite data --driver "python3 rewrite/check/calldriver.py --suite data" \
        --cli "python3 $PWD/rewrite/check/pycli.py"

Suites: `data` (batch A: tomlwrite, userdata, livefile, profiles, companions, nedesigns, cameralog, parkinfo's naming
half), `gen` (batch B: the generator's later stages and districts.py).

## Excluded

- `z/bad-cut00`: the Python decoder never returns. The frame is cut inside its first block header, and it
  reads zero-size, not-last raw blocks past the end forever.

## Determinism

The oracle, run as a driver against its own cache right after `--fill`, agreed on every case of both
suites (two runs of the oracle, 2026-12-04).

## Wider side-by-side check (`wide.py`, 2026-12-04)

`wide.py --rct PATH --data DIR [--shipped DIR]` runs the Python tools and `rct` (and, with --shipped, `rct` from a
data folder laid out by `tools/mkshipped.py`, without `RCT_SCREENSAVER_ROOT`, as the game runs it) on parks the
suites never saw: 58 cases of every tool's command line (seven build option sets, the cache, installs, every live
task the game starts, bakes, bundles, the importer with a stand-in OpenRCT2, the surveys) and 18 failure cases
(bad TOML, missing or truncated parks, bad options, unknown sequences). Each implementation works in its own copy of
the playlists; exit codes, printed output and every written file are compared, JSON as data, PNGs by pixels, gzip
parks and zips by content. `DIR` holds `wide.toml` and the parks and downloads it names (`parks/`, `zips/`).

First run (Linux, 14 library parks not in the suites plus 7 NE downloads with .sv6/.sv4 saves, loose objects and a
companion script): every output and file the same. What differs by design: the shipped layout does not copy the
plugin into the user folder (the engine loads it from `<data>/plugin`), deflate bytes in zips and parks, help text
wrapping, and the wording of crash-type errors (Python's exception text vs the port's). Python ~31 min, rct ~2 min.
