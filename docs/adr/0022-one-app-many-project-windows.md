# ADR 0022: One app, a window per project

- **Status:** accepted: option A, opening asks This Window / New Window each time (maintainer, 2026-11-29, D-576). Proposed the same day. Done: stages 1 and 2 (D-577), 3 (D-578), 4 (D-579), 5 (D-580).
- **Builds on:** D-375 (File ▸ Open… starts another copy of the app), D-376 (Close Project and the welcome screen restart the app), D-568 (the title bar's project picker), ADR 0013 (secondary windows).

## Context

The maintainer asked for RustRover's behaviour: one OxIDE, with a window per open project, choosing whether a project opens in this window or a new one, and the welcome screen as a window of the same app.

How it works now:

- **One project per process.** `main` builds one `Workbench` and hands it, inside a `KitWindow`, to `oxide_ui::run`. The host (`Host<V: View>`) has one main window and the view's secondary windows (Settings, Find in Files, documentation, overlays).
- **Opening another project, or the welcome screen,** starts another copy of the app: `open -n` on the bundle, else the program run again (`platform::open_instance_with`). Close Project and Restart start a copy and `exit(0)`.
- **What that costs the user:**
  - a Dock icon per project (each is an app to macOS);
  - no Window menu listing projects;
  - each project pays the full start-up (grammars, themes, plugins);
  - Finder or Dock opens don't reach a running copy;
  - closing the last project quits rather than showing the welcome screen.

What's per process today but would have to be per project:

- the host's single main window, its surface, its title bar and its waker;
- the menu bar's validation and dispatch, which go to the one view;
- the workbench's thread-local profile choices (`profile::CHOICES`);
- `exit(0)` on Close Project and Restart.

Most other process-wide state is app-wide by nature and can stay shared:

- themes;
- the component registry;
- file types;
- the agent fetcher;
- the trackpad setting.

## Options

### A. One process, a window per project (recommended)

The host holds any number of top-level windows, each with its own view: a project's workbench, or the welcome screen.

- **The menu bar** validates and dispatches to the key window's view.
- **App-level actions** go to an app delegate: New Project, Open…, Open Recent, Welcome Screen, Quit, and the Window menu's list of projects.
- **Opening a project** asks "This Window / New Window" (RustRover's prompt, with a "don't ask again" setting). It focuses the window if the project is already open.
- **Close Project** closes its window. Closing the last one shows the welcome window instead of quitting.
- **Launching `oxide <folder>` while OxIDE runs** hands the folder to the running copy over a small local socket in the data folder. The Finder and the Dock already go through LaunchServices to the running app, once nothing uses `open -n`.
- **Quitting** saves every project and remembers which were open, to reopen them all.
- **Each workbench keeps its own servers, analysis thread, watchers and state,** as now. Grammars, themes and plugins load once.

Cost: large, about one to two weeks in stages (below).

- **Host:** windows as a list, each with a view, surface and title bar.
- **Kit window:** per-window delegates.
- **Workbench:** whatever assumes it's alone.
- **App startup:** the welcome screen becomes a view.

### B. "Open in This Window" in place; New Window still a process

Replace the workbench inside the same window: tear it down and build the new project's. New Window, the welcome screen and the rest stay as now.

- Cost: about two or three days.
- Gives the most common case (switch project) without a restart.
- Keeps a Dock icon per extra window, no Window menu, and no single app.

### C. Keep processes, coordinate them

A running copy forwards opens to the right process, and the processes share a list of open projects.

- They're still separate apps to macOS: a Dock icon each, and menus that can't list each other's windows.
- It adds IPC without giving what was asked.

## Recommendation

A, in stages, each usable and committed on its own:

1. **Host: several top-level windows.** Each has its own view, surface, title bar, damage and waker, and the menu bar goes to the key window. Verify: two kitchen-sink windows, damage checks and idle CPU.
2. **App delegate and two kinds of window.** Project windows (a workbench each) and the welcome window, built by an app-level factory from `main`'s current start-up code. Make the workbench safe to run beside another: per-project profile choices, and no `exit(0)` on Close Project or Restart. Verify: two projects open at once, each with servers and Find in Files; snapshots of both.
3. **Opening.**
   - This Window / New Window, with a setting.
   - The title bar's project picker and the welcome window's recent list open in-process.
   - Focus a project that's already open.
   - Close Project returns to the welcome window when it's the last.
   - A Window menu listing the projects.
4. **One app.**
   - Drop `open -n`.
   - Forward `oxide <folder>` to a running copy over a local socket.
   - Take the Finder's and Dock's opens.
   - Remember the open projects and reopen them all on launch.
   - Restart reopens them.
5. **Measure.**
   - Start-up of a second project in-process vs a new process.
   - Memory with two projects.
   - Idle CPU with two windows.

## Consequences

- **A crash takes every open project with it.** Today one project's crash leaves the others running. Autosave (D-076) limits the loss; a panic in one workbench could later be caught per window.
- **Memory is shared:** a second project costs its own servers and analysis, not a second copy of everything.
- **The `View` trait and `oxide_ui::run` change shape:** they become multi-window. The spikes and the kitchen sink need updating, through a single-window compatibility wrapper.
- **The Dock and app menus become meaningful:** recent projects, and the open windows.
