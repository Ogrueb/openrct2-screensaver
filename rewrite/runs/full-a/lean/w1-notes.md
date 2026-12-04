# w1 notes: textkit (tomlwrite, cameralog)

Result: data suite, 205/205 cases (attempt 1). Clippy clean, unit tests pass.

## Design
- `textkit::tomlwrite`: `dumps(&Value, header) -> Result<String, Error>`, `patch(text, &Value) -> Result<Option<String>, Error>`
  (`None` = Python's None), `parse(text, strict)` (TOML to `serde_json::Value`, via the `toml` crate), `round_trips`.
  The Python `_Doc` is a `Doc` struct over bytes with `Seg::{Key,Index}` paths; edits are applied back to front
  with the same tie-break. Python's LookupError (also KeyError/IndexError) became `Bail::Unsupported`.
- `textkit::cameralog`: typed `View`, `Row`, `Settings`; `values`, `read(path, &mut Write)`, `analyse(&mut [View], &Settings)`,
  `triggers`, `period`, `print_triggers`, `sec`, and `run(&Options, out)` (the table output of `main`).
- `textkit::pytext`: Python text helpers (`split`, `strip`, `splitlines`, universal newlines, `parse_int`, `parse_float`,
  `float_repr`, `json_string` with ensure_ascii, `py_eq`).
- Conversion of tagged values lives in the driver; argparse emulation (prefix abbreviations, `--x=v`, negative numbers, exit 2) in the CLI.

## Quirks kept
- `BARE_KEY` regex `$` accepts a trailing newline; `1 == 1.0` and `True == 1` in the final "reads back as data" check (`py_eq`).
- `repr(float)` layout (exponent when exp < -4 or >= 16); `splitlines` Unicode separators; `\n{3,}` collapse also inside strings.
- `analyse` pairs changes with stills by position (zip), as the Python does; round-half-even for `round`.
- `%d` of a float tolerance truncates.

## Decisions / limits
- NaN/inf floats are not representable in `serde_json::Value`: TOML `nan` reads as null (patch/--check differ from Python only there).
- Digits in the log regexes are ASCII `[0-9]` (Python `\d` is Unicode); ints are i64.
- `--check` of a file holding dates fails (the Python's dumps raises TypeError); in `patch` a date in the old text never equals data.
- Argparse `--help` text is hand-written for 80 columns, untested against Python.
- No project-root function: neither tool reads repository files by itself.
- Dependencies added: toml 0.8 (preserve_order), indexmap, regex (all in the allowed list).
