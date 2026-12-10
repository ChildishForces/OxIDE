# ADR 0009: The debugger

- **Status:** accepted (maintainer, 2026-11-22). Logged as D-165.
- **Builds on:** ADR 0006 (languages and profiles), D-142 (run configurations and runnables), D-068 (language servers over a protocol, out of process).

## Context

A daily-use Rust IDE needs a debugger: breakpoints, stepping, the stack, variables. Debuggers are language-specific (LLDB for Rust and C, others elsewhere), but the UI around them (breakpoints, the Debug window, stepping) is IntelliJ's XDebugger for every language. The Debug Adapter Protocol (DAP) is the standard between the two, as LSP is for language servers.

## Decision (maintainer)

1. **The debug adapter is part of the language** ("the driver for the debugger is a component of the language"), like its language server. The Rust language uses **`lldb-dap`** (LLVM's own adapter: on macOS from Xcode via `xcrun`, otherwise LLVM's or swiftly's), its path a setting. Building the program to debug is tooling, so it belongs to the profile: Cargo builds the binary or test executable and says what to launch, and the toolchain's Rust pretty-printers (`lldb_lookup.py`) are loaded so values read as Rust.
2. **Scope of the first milestone:** breakpoints and stepping; the Debug tool window; inline values and Evaluate Expression; conditional breakpoints, hit counts and log messages, with a Breakpoints list.
3. **Layout: IntelliJ's Debug tool window** (⌘5, bottom): its toolbar (Resume, Pause, Stop, Step Over/Into/Out, Run to Cursor), Frames beside Variables, Watches, Console as a tab, and a tab per session, like the Run window.

## Design

- **`oxide-dap`** (platform): a DAP client, out of process like `oxide-lsp` (the UI thread never waits; messages arrive as events with a waker), plus typed requests and responses for the subset used.
- **Languages** contribute `DebugAdapter`s (which files, how to start the adapter from settings, and language bits of the launch: e.g. `sourceLanguages`). **Profiles** contribute `DebugRunner`s: for a runnable, the build to run first (shown in the Debug window) and the launch (program, args, cwd, env, adapter extras such as init commands).
- **The workbench** owns breakpoints (per file, following edits like other markers), sessions, the Debug window and the editor's debug decorations.

## Consequences

- Without a language's adapter installed, Debug says so and offers its setting. No download.
- Other languages bring their own adapters (TypeScript: `js-debug`) without platform changes.
