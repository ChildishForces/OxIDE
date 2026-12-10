# ADR 0010: Run configurations

- **Status:** accepted (maintainer, 2026-11-22). Logged as D-170.
- **Builds on:** D-142 (run markers and the Run window), ADR 0006 (languages and profiles), ADR 0009 (the debugger).

## Context

Until now a "run configuration" was only what a gutter ▶ produced on the spot: a command with no name to choose, nothing to edit, nothing kept. Debugging needs more: running the same test again under the debugger, with arguments or environment variables changed, without hunting for its ▶. IntelliJ's model is named configurations of a type (Cargo, Application, Shell Script…), a selector in the title bar, temporary ones made by the ▶, and the Edit Configurations dialog.

## Decision (maintainer)

1. **The run widget is in the title bar** (IntelliJ's New UI): the selected configuration with a dropdown, then Run, Debug and Stop.
2. **The first version covers all four:** temporary configurations from a ▶ (selected when made, kept up to five, can be saved); the Edit Configurations dialog (a list beside a form: name, the type's fields, working directory, environment variables; add, copy, remove); configuration types from profiles (Cargo) plus a platform type for any program; the Run…/Debug… popups (⌃⌥R / ⌃⌥D) with Edit Configurations… at the bottom.
3. **Storage per configuration, as IntelliJ's "Store as project file":** a shared configuration lives in the project (`.oxide/run.toml`, readable and committable), the rest in the workspace state with the temporary ones.

## Design

- **A configuration** is a name, a type id and the type's values (strings, keyed by field), plus environment variables (every type) and whether it's shared or temporary.
- **A configuration type** (`run_configs::ConfigType`) declares its fields (each a text, a choice or a toggle with a default), turns values into a command (`RunConfig`), optionally into a debug plan (with the language whose adapter debugs it), and makes values for a language's runnable (the ▶). Profiles contribute types; they replace D-142's runners and D-167's debug runners, so a ▶ and an edited configuration go through the same code.
- **The platform's "Program" type** runs any executable with arguments in a folder. It can't be debugged until a language claims it (a later choice of adapter).
- **The Cargo type** is RustRover's: a Cargo command line (`test --package p --lib models::tests::adds -- --exact`) and a working directory. Debugging it derives the build (`run` → `build`, `test` → `test --no-run`) and the launch from the same command line.
- **In the project file,** paths under the project are written relative to `$PROJECT_DIR$`, so the file is the same on every machine.

## Consequences

- One code path for the ▶, the title bar, the popups and the dialog.
- A shared file may be edited by hand or by teammates; it's read when the project opens (a watcher can come later).
