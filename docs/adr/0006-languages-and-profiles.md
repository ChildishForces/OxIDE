# ADR 0006: Languages and profiles

- **Status:** accepted (maintainer, 2026-11-22). Logged as D-144.
- **Refines:** D-070 (Language Profiles), ADR 0004 (Rust as the flagship), ADR 0005 (syntax highlighting). Closes the "ecosystem-mode system" item from D-062.

## Context

Until now a **Language Profile** (D-070) carried everything language-specific: the Rust profile brought the Rust grammar *and* Markdown's, rust-analyzer, run markers, the Cargo tool window and Cargo sync. A profile is activated only when it detects its project (a `Cargo.toml`), so a Rust file opened outside a Cargo project lost its colours, and Markdown highlighting depended on Rust tooling.

The maintainer (2026-11-22): language support must be separate from profiles. "Profiles will be for providing language specific tooling, language support needs to be a separate thing because, just because I have a Rust focus, doesn't mean I should have TS support." The breadcrumbs work (D-143) made the need concrete: symbol kinds and icons belong to the language, not to Cargo.

## Decision

**Two kinds of contribution, in two kinds of crate:**

| | Language (`oxide-lang-<name>`) | Profile (`oxide-profile-<name>`) |
|---|---|---|
| What it is | What the IDE knows about a language | A build tool or ecosystem's tooling |
| When active | Always (every installed language) | When it detects the project |
| Trait | `oxide_workbench::language::Language` | `oxide_workbench::profile::LanguageProfile` |
| Contributes | grammar and queries, scopes and symbols, source file icons, its language server, runnables | tool windows, sync tasks and actions, project-file icons, excluded folders, runners, server settings |
| Rust | `oxide-lang-rust`: tree-sitter-rust, rust-analyzer, `fn main`/tests | `oxide-profile-rust`: Cargo |
| Markdown | `oxide-lang-markdown`: both grammars | none |

A profile depends on the languages it serves (`oxide-profile-rust` → `oxide-lang-rust`); a language never depends on a profile.

**The maintainer's three choices:**

1. **Language servers: the language brings its server; a profile may tune it** ("Language, profile can tune"). `LanguageServer` stays in the language with neutral defaults (rust-analyzer: `checkOnSave` off, because checking runs the build tool). Profiles add `server_settings: (language_id, json)`, which are deep-merged over the defaults (`language::tune_servers`). The Rust profile turns on Clippy on save (D-125).
2. **Crates: `oxide-lang-*` and `oxide-profile-*`.** A boundary test (`language_crates_bring_no_tooling`) keeps tooling out of language crates: no processes (`std::process`, `Command::new`) and no build-tool commands (`"cargo"`, `clippy`, `"npm"`, `"tsc"`). Language crates may name their server and the files it loads projects from (`Cargo.toml` for rust-analyzer's workspace root).
3. **Runnables: the language finds them, the profile runs them** ("Language finds, profile runs"). A language reports `Runnable { line, kind: Main | Test { path } | TestGroup { path } }`, with paths *within the file*. A profile's `Runner` for that language id turns one into a `RunConfig`, adding what only the tool knows: the target (bin, lib, test, example) and the module path from the file's place in its package. A runnable that no runner accepts shows no ▶.

## Consequences

- A Rust file outside a Cargo project still gets colours, sticky headers, breadcrumbs and rust-analyzer (in single-file mode); it gets no Cargo tool window, Clippy, or ▶.
- Adding TypeScript means `oxide-lang-typescript` (grammar, tsserver or a TS language server, test runnables) plus profiles such as `oxide-profile-node` (npm scripts, package.json sync) or `oxide-profile-deno`, which can share the one language.
- Languages are installed in the app's list (`languages()` in `oxide-app`), with no per-project switch yet. A setting to disable an installed language, and loading languages as WASM plugins (ADR 0005's runtime grammars), are later steps that use the same trait.
- The trait is still called `LanguageProfile` to limit churn; renaming it `Profile` is cosmetic and can happen any time.

## Revisit

When a second profile for the same language exists (two runners or two sets of server settings for one language id): decide precedence then. Today runners are tried in order and settings merge in order.
