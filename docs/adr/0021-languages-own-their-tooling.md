# ADR 0021: A language owns its tooling (profiles move into language crates)

- **Status:** accepted (maintainer, 2026-11-29). Logged as D-564.
- **Supersedes:** the crate split of ADR 0006 (D-144): `oxide-profile-<name>` crates. **Keeps** ADR 0006's other rule: a language's editing support never depends on detecting its project.
- **For:** ADR 0020 (components): a language becomes one thing to install, with its tooling.

## Context

ADR 0006 split what OxIDE knows about a language (`oxide-lang-<name>`, always on) from a build tool's or ecosystem's tooling (`oxide-profile-<name>`, on when it detects its project), into two kinds of crate. The split's purpose was that a Rust file outside a Cargo project keeps its colours, and Markdown doesn't depend on Rust's tooling.

Components (ADR 0020) make a language something to install and remove. Two crates per language make that two things, and every language with tooling needs both. The maintainer (2026-11-29): "I actually think maybe we should merge profiles into the language crates, in opposition to my earlier decision", for components.

## Decision (the maintainer's choices, D-564)

1. **One crate per language:** `oxide-lang-<name>` holds its tooling too. Each `oxide-profile-<name>` crate's code moves into its language's crate under `src/tooling/`, and the profile crates go.
2. **Tooling is still detected:** a language's tooling stays a `LanguageProfile` (`detect`, `activate`, `project_root`, `opens_as`, `docs`), and the language offers it: `Language::profiles()`. It turns on only when it detects its project, as now. The language's editing support (grammar, server, run configurations) is always on. ADR 0006's guarantee holds.
3. **Build tools for several languages go into the main one:**
   - Gradle and Maven into Java's crate;
   - .NET into C#'s.
   - TypeScript, Go, Python, Rust and Swift are one-to-one already.
4. **Required dependencies:** a language names the languages it needs (`Language::requires()`, their ids). Kotlin and Groovy require Java, whose crate has Gradle and Maven.
   - **Components:** installing a language installs what it requires, and removing one that another needs is refused (or offered with its dependents).
   - **Built-in languages:** for these, `requires` documents the link, and a test checks every id names a known language.
5. **The title bar's picker stays:** Automatic (every detected tooling), or one language's tooling alone. Its entries are now the languages' profiles.
6. **The boundary:**
   - **Platform crates** still name no language or tool.
   - **Language crates** run tools (processes, build-tool commands) only in `src/run.rs` (run configuration templates, D-174) and `src/tooling/` (what was the profile). `tests/profile_boundary.rs` checks it.

## Consequences

- **Eight crates fewer.** Each language with tooling is one crate, one component, one page set in the documentation (a language's docs and its tooling's).
- **Mechanical moves:** the profile code moves as it is, its tests with it. `crate::` paths are fixed, and the app takes profiles from its languages instead of a separate list.
- **Plugins** (ADR 0018) keep contributing languages, and tooling stays built in until the plugin API grows it.
- **CLAUDE.md's rules** on languages and profiles are rewritten to match.

## Revisit

- If a build tool ever serves languages none of which is its "main" one, it could become a language-less crate again, required by those languages.
