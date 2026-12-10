# ADR 0011: Run configuration templates belong to languages

- **Status:** accepted (maintainer, 2026-11-22). Logged as D-174. Supersedes part of ADR 0006 (language crates run no tools) and moves ADR 0010's configuration types from profiles to languages.
- **Builds on:** ADR 0006 (languages and profiles), ADR 0009 (the debugger), ADR 0010 (run configurations).

## Context

ADR 0006 split a language (always active: grammar, server, runnables) from its tooling (a profile, active when it detects the project), and kept language crates free of tools: the language found runnables, a profile's runner turned them into commands. ADR 0010's configuration types followed, contributed by profiles.

That split didn't fit run configurations well. The language already owns its debug adapter (ADR 0009), and running and debugging a language's programs is part of what the language is in the IDE; a profile is better at OxIDE's extensions around a tool: tool windows, syncing the project, fetching dependencies, linting on save.

## Decision (maintainer)

**All run configuration templates live with the language.** A language crate contributes its configuration types (`LanguageContributions::config_types`): their fields, the commands they run, how they're debugged, and the configuration each runnable (the gutter ▶) makes. Rust's is Cargo. **Profiles keep OxIDE's extensions** (tool windows, project sync, excluded folders, project-file icons, server settings, actions and background tasks), and no longer contribute run configurations.

## Consequences

- **The tooling rule narrows:** a language crate may run processes and name its tools only in its run configuration templates (`src/run.rs`); the boundary test allows that file and nothing else.
- The ▶ still comes from the language's runnables through a configuration type, now the language's own; without a type for a runnable there's no ▶ (as before without a profile).
- A Rust file outside a Cargo project now gets Cargo configurations too (the type doesn't depend on the profile being active); its ▶ appears only where Cargo can run the runnable (the file is in a package).
- TypeScript's language crate will carry its templates (npm scripts, Node, Deno), and its profiles the tool windows.
