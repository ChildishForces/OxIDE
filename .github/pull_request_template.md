<!--
The title is a Conventional Commit header that reads as a release note:
`type(scope): what a user gets`, e.g. `feat(editor): Find in Files keeps its scope`.
Types: feat, fix, docs, style, refactor, perf, test, build, ci, chore, revert; `!` before the colon marks a breaking change.
One piece of work per pull request (D-1145): a separate fix found along the way gets its own branch.
Delete any section that doesn't apply, and say why where it isn't obvious.
-->

## What and why

<!-- What a user (or contributor) gets, and the problem it solves. Link the issue, discussion or ROADMAP.md item. -->

## How

<!-- The approach, and anything a reviewer wouldn't guess from the diff: the crates touched, new types or settings, what was ported (IntelliJ CE, intellij-rust) and from where. -->

## Decisions

<!-- Every non-trivial decision is a file in docs/decisions/ (D-<unix epoch>.md, from docs/decisions/template.md); list their ids here, and update the guide in docs/contributing/ a decision changes. Choices that are the maintainers' (product direction, licensing, platforms, anything user-visible) are asked, not taken. -->

- D-

## Depends on

<!-- An unmerged pull request this one is branched from, or "nothing". -->

## Checked

<!-- What you ran and what it showed: commands, tests added, snapshots looked at, numbers measured. -->

- [ ] `cargo fmt --all`
- [ ] `cargo clippy --workspace --release --all-targets`: zero warnings
- [ ] `cargo test --workspace`; new behavior has tests next to its code, and the coverage comment's uncovered changed lines are explained or tested
- [ ] UI drawing or damage touched: the relevant `--verify-partial` passes (`editor-spike`, `ui-spike`, `kit-spike`)
- [ ] Layout or a widget's `measure` touched: tests pass under `OXIDE_VERIFY_LAYOUT=panic`
- [ ] Looked at it: snapshots (`--snapshot`) or a live run, in both Dark and Light themes

## Not checked

<!-- What you couldn't verify and why: no live window, a service or tool not available, a platform you couldn't run. "Nothing" is an answer. -->

## Performance

<!-- Anything on the UI thread, in `will_draw`, per frame, per keystroke or growing with the project: numbers before and after (and in the decision). Idle stays near 0% CPU. Otherwise "not performance-sensitive". -->

## User-visible changes

<!--
Required when the pull request changes UI, on the desktop or the phone (D-1797451216):
- a screenshot when a still picture shows the change;
- a short video when it doesn't: motion, scrolling, dragging, a gesture, anything that happens over steps.
Show before and after when something that was there changes, both themes when colors or drawing change, and only made-up data.
Attach them with `gh pr create --attach FILE` (or `gh pr edit`), or drop them here on GitHub; don't commit them.
No UI change: say so, and leave the media out.
-->

- [ ] UI changed: a screenshot (or a video, if a still can't show it) is above, taken from this branch's build
- [ ] User documentation updated (`crates/oxide-workbench/src/docs/pages/`, or the language crate's `docs/`), keys written as `{{action:id}}`
- [ ] Screenshots that show it retaken (`python3 tools/docs-screenshots/shoot.py NAME`) and looked at
- [ ] UI text in American English
- [ ] New commands are actions: a title in the `ActionRegistry`, keys in the `Keymap` (no IntelliJ shortcut taken for something else), a place in the menu bar
- [ ] Colors and motion come from theme tokens (a new token has values in both themes); widgets fill in `accessibility()`

## Compatibility

<!-- Settings keys renamed or removed (and how the old value carries over), saved state, the plugin interface (WIT, the manifest), CLI flags, file formats. Breaking changes are marked `!` in the title. Otherwise "none". -->

## Architecture and dependencies

- [ ] Language- or tool-specific code is in its language crate (`oxide-lang-*`), never a platform crate; tools run only in `src/run.rs` and `src/tooling/` (ADR 0021)
- [ ] The UI thread never waits on a language server, the disk or a process; salsa rules kept (no query on the UI thread, snapshots dropped before a change)
- [ ] New dependencies are pure Rust, Apache-2.0-compatible (never GPL or AGPL) and support macOS, Windows and Linux; a C/C++ one has a decision entry
- [ ] Platform-specific code is behind `cfg` in a `platform` module, with no-ops elsewhere
- [ ] Ported or bundled code keeps its license and NOTICE text beside it

## Docs and roadmap

- [ ] The how-it-works docs describe the code as it now is (`docs/rendering.md`, `ui-kit.md`, `ui.md`, `core.md`, `workbench.md`, `plugins.md`)
- [ ] The ROADMAP.md (or docs/plugin-roadmap.md) item this finishes is removed; open work found along the way is added there
- [ ] All of the feature works as its reference (RustRover, IntelliJ) does; anything left out is genuinely blocked, and the reason is given above (D-630)
