# The documentation's screenshots

The pictures OxIDE's documentation shows (D-1045), taken from OxIDE itself, in the light
and the dark theme. A page shows one with `![What it shows](screenshot:NAME)`; the
Documentation window shows the one for the theme in effect, and the website the one for
its own theme (`oxide docs export FILE [IMAGES]` writes them for it).

```sh
cargo build --release -p oxide-app
python3 tools/docs-screenshots/shoot.py                 # every shot (about 4 minutes)
python3 tools/docs-screenshots/shoot.py commit-window   # some
python3 tools/docs-screenshots/shoot.py --list
python3 tools/docs-screenshots/shoot.py --raw /tmp/raw --theme dark NAME   # uncropped, to find a crop
```

**Retake the ones a change shows** (a tool window's layout, a popup, a dialog), and look at
them before committing: a picture that no longer matches the text misleads more than none.

## How it works

- **`shots.toml`** says, for each shot, the page and section that shows it, the crate that
  keeps it, the project and files to open (`path:line:column` puts the caret), what to do
  once the window is up (`OXIDE_SNAPSHOT_INPUT`: actions, keys, typing, clicks), how long the
  project settles first (its language server's answers), the window's size and the crop.
- **`shoot.py`** prepares the projects once (`todo-service`: OxIDE's `axum-service` fixture with
  a Git history, a branch and work in progress, all dated and signed by "Sam Rivera"), then
  per shot and theme copies one into a temporary home folder (so paths read
  `~/code/todo-service`), runs `oxide --snapshot` with a data folder of its own (the theme
  set, nothing of yours read or written), crops the picture and saves it at 2x as
  `<crate>/<images>/NAME.light.png` and `NAME.dark.png`. Then it writes each crate's
  `shots.rs`, the list its pages take theirs from (`DocPage::with_screenshots`).
- **`frame.swift`** crops, and draws the window's traffic lights where the crop shows the
  title bar's left end, where OxIDE's title bar puts them (a snapshot has only OxIDE's own
  content: macOS draws them in a live window).

The input starts halfway through the snapshot's wait (`OXIDE_SNAPSHOT_WAIT`), so `shoot.py`
works the wait out from `settle` and the input's length; a step past the wait would be
dropped silently.

Language crates keep their own pictures (`docs/images`, `docs/shots.rs`): platform crates
name no language or tool, and `tests/profile_boundary.rs` reads their pages' text, the
screenshots' names included.

## Checks

- `oxide-app`'s `every_screenshot_is_named_and_whole`: every `screenshot:` a page names is
  one of its own, every one it has is named, names are unique, and both themes' pictures are
  PNGs of the same even size.
- The website's tests check that every picture a page names was exported.
