# ADR 0008: Settings

- **Status:** accepted (maintainer, 2026-11-22). Logged as D-159.
- **Builds on:** D-070 / ADR 0006 (languages and profiles contribute features, settings pages among them), ADR 0003 (declarative views for forms and settings), D-105 (remembered project state).

## Context

Choices had piled up in code and defaults: the minimap, sticky headers, Clippy on save, the git binary, indents, fonts. Phase 1 needs a way for the user to change them, and a model that languages and profiles contribute to.

## Decision (maintainer)

1. **Storage: the UI over a readable file.** The Settings dialog is the main way in. Global settings live in `settings.toml` in OxIDE's data folder (`~/Library/Application Support/OxIDE` on macOS; `OXIDE_STATE_DIR` in tests), written as nested TOML tables (`[editor] minimap = true`). It may be edited by hand, and edits apply live. Only values that differ from the defaults are written.
2. **Scopes: global, with per-project overrides** for settings that make sense per project (indent, Clippy on save, excluded folders…), stored with the project's remembered state (IntelliJ's IDE vs project settings). A project value wins over the global one.
3. **The window: IntelliJ's modal Settings dialog** (⌘,): a searchable tree of pages on the left (Appearance & Behavior, Editor, Keymap, Version Control, Languages & Frameworks…), the page on the right, OK / Cancel / Apply.
4. **First pages:** Appearance & editor, Keymap, Version Control, and pages contributed by languages and profiles (rust-analyzer, Cargo).

## Model

- A setting is declared once (`SettingDef`: key, title, help, page, kind, default, whether a project may override it). The platform declares its own, and languages and profiles add theirs through their contributions. The dialog's pages are generated from these declarations; the Keymap page is hand-built.
- Consumers read typed values and react to a change counter, so a change (the dialog, or the file edited by hand) applies without a restart where possible. Language server settings come from settings and restart the server when they change.

## Consequences

- Settings keys are a public format (people will edit the file), so renaming one later needs a migration.
- Per-project values aren't in the repository (they're in OxIDE's state), so they aren't shared with a team. A committed project file can come later without changing the model.
