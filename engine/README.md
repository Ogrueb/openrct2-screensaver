# Engine patches

Patches against the OpenRCT2 release named in `VERSION`, applied in file-name order. Design
and plan: `docs/engine-patches.md`.

- `patches/*.patch`: `git format-patch` output, one commit per patch.
- `.github/workflows/engine.yml` builds Windows x64 binaries on GitHub Actions (same scripts as
  OpenRCT2's own CI, 25 to 40 minutes) and uploads `openrct2.exe` and `openrct2.com` as an
  artifact. Installing a build means replacing those two files in a stock install of the same
  release; the data files are unchanged by the patches. Every build's artifact also holds `data/` (the
  screensaver's plugin and generator, the Rust program `rct` built from `rewrite/` with its data; `tools/mkshipped.py`),
  which goes into the install's own `data` folder.
  Its `Linux x64` job (OpenRCT2's Ubuntu 24.04 portable recipe) uploads a whole portable build
  instead, `openrct2-<tag>-openrct2-screensaver-linux-x64.tar.gz` (an `OpenRCT2/` folder with the
  `openrct2` binary, `libopenrct2.so` and `data/`): untar it and run `./openrct2` from the folder.
  Untested on a desktop yet (`docs/enhancements.md`, Linux item).

A release build leaves out 0025 (diagnostics; the workflow matches its name): run the workflow by hand with "Release build" ticked,
which applies 0001-0024 only.
With "publish_tag" set too (e.g. `v0.2.0`), it then makes a draft GitHub release from the build: the
Windows zip and the AppImage (named `-beta`), the notes from `docs/releases/<tag>.md` (first line the
title). Check the draft on the releases page and publish it there.

To work on a patch locally, clone OpenRCT2 at the release tag, `git am` the patches in order,
edit (`git rebase -i` to change an earlier patch), and regenerate the whole series in one run with
`git format-patch --zero-commit --no-signature -N v0.5.7 -o <repo>/engine/patches`, after
clearing the folder, so the headers stay uniform.

## The series

Grouped by topic, the groups that could go upstream first, so each group applies on its own
on top of the ones before it. Comments in the patches name no project and use US English.

| Patch | Group | What it does |
|---|---|---|
| 0001 | Palette | The interface keeps the stock black when a water object lightens index 10 |
| 0002 | Ride music | "Ride music" as a title screen music choice, cross-faded across park loads |
| 0003 | Background loading | Read the next park and its objects on a thread |
| 0004 | Background loading | Import the next park into a second game state, then swap |
| 0005 | Background loading | A backward seek keeps background loading |
| 0006 | Background loading | Register the next park's objects a few milliseconds per tick |
| 0007 | Background loading | Switch parks only once all objects are registered |
| 0008 | Plugin API | `TitleSequence.backgroundLoading` |
| 0009 | Plugin API | `TitleSequence.fadeSounds(level, ms)` |
| 0010 | Plugin API | `TitleSequence.nextParkReady` and `holdSwitch` |
| 0011 | Screensaver mode | The mode: settings in memory, `--screensaver`, Esc, mouse to the plugin, the arrow cursor kept |
| 0012 | Screensaver mode | The main menu's Screensaver button |
| 0013 | Screensaver mode | The overlay at the window's resolution |
| 0014 | Screensaver mode | Renderer, volumes, weather and time of day settings |
| 0015 | Screensaver mode | The menu icon and game sprites on the overlay |
| 0016 | Screensaver mode | Plugin files in `<user dir>/screensaver/live` and the clipboard (`screensaver.readFile`, `writeFile`, `listFiles`, `clipboard`) |
| 0017 | Screensaver mode | Builds started from the game: `screensaver.build(sequence)`, `buildStatus`, `cancelBuild`, `applyBuild` (the generator named in `screensaver/generator.json`, run in the background; its build copied into the playing sequence, whose script is reloaded) |
| 0018 | Screensaver mode | Playlist bundles through the system's file dialog: `screensaver.exportPlaylist(sequence)` and `importPlaylist()` show the Save or Open dialog and run the registered generator on the picked file (`--live-export`, `--live-import`); `buildStatus.task`; `applyBuild` also installs and plays a sequence that is not playing (an imported playlist) |
| 0019 | Screensaver mode | Parks and new playlists through the system's dialogs: `screensaver.addPark(sequence)` (Open dialog, `--live-add`), `newPlaylist()` (folder dialog, `--live-new`), `copyPlaylist(sequence)` (Save dialog in the user's playlists folder, `--live-copy`); `buildStatus.task` names them `add`, `new`, `copy` |
| 0020 | Screensaver mode | A generator and plugins shipped in the data folder: `<data>/plugin/*.js` load unless the user plugin folder has a file of the same name (overlay images fall back there too); `screensaver/generator.json` names a Python and its `mksequence.py`, or the native generator `rct` (`rct.exe`) with the script `mksequence`; with no usable one, or a Python one inside `<data>/screensaver` (an earlier release's), builds run `<data>/screensaver/rct`; `screensaver.generator` (`available`, `shipped`, `python`, `script`, `reason`) |
| 0021 | Load window | A grid view in the file browser: each park a tile with its embedded preview (customize menu, List view / Grid view; `file_browser_grid_view`). Stands alone on stock v0.5.7 (0021-0023 apply without the rest); first of the park gallery patches (`docs/park-gallery.md`) |
| 0022 | Load window | Preview renders: `openrct2 screenshot <file> <image> preview <w> <h>` frames a park on its built area at its saved angle; the Load window renders files without one in the background (its own executable, hidden) into the cache folder's `previews`, and tiles and the preview pane show them (`docs/park-gallery.md`) |
| 0023 | Load window | Park gallery: a Gallery button lists the parks in the user directory's `gallery` folder and the folders added to it (with subfolders) as a grid; the customize menu adds and removes folders (`file_browser_gallery_folders`) (`docs/park-gallery.md`) |
| 0024 | Screensaver mode | The park gallery in the plugin API: `screensaver.gallery` (`version`, `folders`, `entries`, `addFolder()`, `removeFolder(path)`, `requestPictures(paths)`, `refresh()`, `scanDetails()` and `detailsStatus`: the generator's park details scan as its own idle process) over a shared gallery module (`interface/Gallery`: the Load window's folders and renders, and an index of the gallery's parks read in the background, cached in `gallery-index.json`); `addPark(sequence, paths)` and `newPlaylist({ paths })` for parks picked there (generator: `--park-list`, `--live-new-parks`); `screensaver.paused` holds the title screen still (`docs/park-gallery.md`) |
| 0025 | Diagnostics | Park load timings and the perf log (`--perf-log`); test builds only, dropped for release |

The final patched tree is the same as before the regrouping apart from comments.

## Numbering before 2026-11-03

Older notes, commits and PRs use the numbers by date. Old to new: 0001 → 0016 (timings),
0002 → 0003, 0003 → 0004, 0004 → 0008, 0005-0007 unchanged, 0008 → 0001, 0009 → 0002, 0010 → 0009,
0011-0013 unchanged, 0014 → 0010, 0015 → 0016 (perf log), 0016 → 0014, 0017 → 0015.
On 2026-11-10 the files and clipboard patch came in as 0016 and diagnostics moved to 0017; on 2026-11-11
builds from the game came in as 0017 and diagnostics moved to 0018; on 2026-11-12 playlist bundles came in as
0018 and diagnostics moved to 0019; later that day parks and new playlists came in as 0019 and diagnostics moved
to 0020; on 2026-11-13 the shipped generator and plugin came in as 0020 and diagnostics moved to 0021; on 2026-11-15 the Load window's grid view came in as 0021 and its preview renders as 0022, and diagnostics moved to 0023; on 2026-11-16 gallery folders came in as 0023 and diagnostics moved to 0024, then the gallery's plugin API came in as 0024 and diagnostics moved to 0025.
