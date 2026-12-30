# Contributing to OxIDE

Thanks for helping. OxIDE is a JetBrains-class IDE written entirely in Rust; [`README.md`](README.md) says what it does, [the architecture guide](docs/contributing/architecture.md) how it's built, and [`ROADMAP.md`](ROADMAP.md) says what's still to come.

By taking part you agree to follow the [code of conduct](CODE_OF_CONDUCT.md). Security vulnerabilities go privately to the maintainers, never into a public issue: see [`SECURITY.md`](SECURITY.md).

## Ways to help

- **Report a bug:** Help ▸ Submit a Bug Report… in OxIDE opens an issue with your system's details filled in, or use the [bug report template](https://github.com/ChildishForces/OxIDE/issues/new/choose). Steps to reproduce help most.
- **Ask for a feature:** Help ▸ Submit Feedback…, or the feature request template. OxIDE follows RustRover and IntelliJ, so say how they do it.
- **Write code:** pick an item from [`ROADMAP.md`](ROADMAP.md) or an open issue. For anything large, open an issue first so the approach can be agreed before you build it.
- **Improve the documentation:** the user documentation is in `crates/oxide-workbench/src/docs/pages/` and each language's `docs/`; how OxIDE works inside is in `docs/`.
- **Add a language:** as a crate (`crates/oxide-lang-<name>`), or as a plugin without touching OxIDE at all ([`docs/plugins.md`](docs/plugins.md)).

## Building and running

You need **macOS 14 or later** on Apple Silicon and **Rust 1.97 or later** (wasmtime needs it; D-378). The code is cross-platform by construction (D-003), but Windows and Linux aren't built or tested yet. To build plugins, add their target: `rustup target add wasm32-wasip2`.

```sh
cargo build --release -p oxide-app
./target/release/oxide                 # the welcome screen, or the projects you had open
./target/release/oxide path/to/project # open a folder as the project
```

Use release builds: debug builds work, but they're slower to draw and to analyze. OxIDE runs once, so quit an installed OxIDE first, or your build hands its request to that one.

`fixtures/axum-service` is a sample project to try it on. Type in a copy of it, not in the original, because OxIDE saves automatically (D-076).

To see every reusable widget, run the UI kitchen sink and style guide:

```sh
cargo run --release -p oxide-ui --example kitchen-sink [-- --story Tabs] [--light]
```

[Architecture and repository layout](docs/contributing/architecture.md) shows where everything is, and [Build and release](docs/contributing/build-release.md) covers packaging the app, CI and releases.

## The rules

The project's working rules are in [`CLAUDE.md`](CLAUDE.md). The name is for coding agents, which read it, but the rules apply to everyone. Read it before your first change. The essentials:

- **One pull request per piece of work** (a feature, a fix, a small change), on a branch from the latest `main`. Release notes are made from pull requests, so a PR that bundles unrelated work hides it. A separate fix found along the way gets its own branch.
- **The title reads as a release note:** `type(scope): what a user gets`, as the [pull request template](.github/pull_request_template.md) shows. The template's sections ask what a reviewer will: what and why, how, what you checked and what you couldn't.
- **A change to the UI comes with a screenshot** in the pull request, or a short video when a still picture can't show it (motion, a gesture, several steps).
- **Read the guide for your area** in [`docs/contributing/`](docs/contributing/README.md): the rules and designs that hold today, with why.
- **Log decisions.** Each non-trivial decision is a file of its own in [`docs/decisions/`](docs/decisions/README.md), `D-<unix epoch>.md` from [the template](docs/decisions/template.md): what, why, and when to revisit. Big, hard-to-reverse choices (product direction, licensing, platforms, anything user-visible) start as an ADR in [`docs/adr/`](docs/adr/) with options and a recommendation, and the maintainers decide.
- **Finish what you start.** A feature is done when it works as its reference (RustRover, IntelliJ) does, not when the main path works.
- **Keep the docs current:** the how-it-works docs for what you change, and the user documentation (with retaken screenshots) for what users see.
- **Language-specific code lives in its language's crate.** Platform crates never name a language or tool (a test enforces it).

## Before every commit

```sh
cargo fmt --all
cargo clippy --workspace --release --all-targets   # zero warnings
cargo test --workspace
```

If you touched drawing, damage or layout, also run the pixel-exact and layout checks below. CI runs the tests and measures coverage on every pull request.

## Checking and measuring

**Verifying drawing and layout:**

```sh
cargo run --release -p editor-spike -- --verify-partial   # partial redraws vs full ones, pixel-exact
cargo run --release -p ui-spike     -- --verify-partial
cargo run --release -p kit-spike    -- --verify-partial
OXIDE_VERIFY_LAYOUT=panic cargo test --workspace          # incremental layout vs a fresh one
```

**Seeing the app without a screen:** `oxide --snapshot out.png` renders a project window headlessly. You can script it with `OXIDE_SNAPSHOT_INPUT` (actions, typing, clicks, keys) and size it with `OXIDE_SNAPSHOT_SIZE`.

**Finding what's slow:**
- `OXIDE_TRACE_STALLS=1` names slow frames and inputs.
- `OXIDE_TRACE_STEPS=1` gives the cost of each per-frame step.
- `OXIDE_LOG_ACTIONS=1` logs keys and actions.
- `OXIDE_BENCH_ACTIONS` drives actions frame by frame.

All of these are described under "Verification" in [`CLAUDE.md`](CLAUDE.md).

## Reviews

Every pull request gets an automatic review from [DeepSource](https://deepsource.com): static analysis of the Rust, shell and Python code, and an AI review (its settings are in [`.deepsource.toml`](.deepsource.toml) and its dashboard). Treat its comments as suggestions: fix what's right, and reply to say why when it isn't. You can ask it for a review in a comment (`@deepsourcebot`). It never approves: a maintainer reviews and merges every pull request.

## Licensing of contributions

OxIDE is licensed under the [Apache License 2.0](LICENSE). Unless you say otherwise, anything you submit for inclusion is licensed under it too (the license's section 5); there's no separate agreement to sign. You keep the copyright in your contributions.

- **Dependencies** must be compatible with Apache-2.0 (permissive, or MPL-2.0); never GPL or AGPL. OxIDE is pure Rust: a C or C++ dependency needs a decision entry first.
- **Ported code** from IntelliJ Community (Apache-2.0) or intellij-rust (MIT) is welcome; keep its license and NOTICE text with it and mark it as modified.
- **Bundled files** from other projects (grammars, queries, icons, fonts) keep their license file beside them, so the app's third-party notices find it.

The OxIDE name and logo aren't covered by the code's license: see [`TRADEMARKS.md`](TRADEMARKS.md).

## Using coding agents

Agents are welcome. `AGENTS.md` and `CLAUDE.md` give them the same rules as everyone. You're responsible for what you submit: review it, run the checks, and say in the pull request what was and wasn't verified.
