---
id: live-preview
title: Live previews
group: Run and debug
order: 63
summary: The Preview tool window: showing the previews a UI framework defines in your source, live, on a chosen device, in light or dark appearance.
---
Some UI frameworks let you write **previews** in your source code: small blocks that show a view with sample data. When the project's profile supports its UI framework's previews, OxIDE renders them live in the **Preview** tool window, at the right of the window. The preview is built again as you edit, so you see your changes without running the whole app.

The Preview tool window is offered only while a profile that supports previews is active. Markdown and other document previews are different: they open beside the file in its tab (see [File previews](doc:file-previews)).

## Show a preview

Each preview in a file has a ▶ in the editor's gutter, on its line. Click it: the preview is sent to the **Preview** tool window, which opens if it was closed. You can also open the window yourself with {{action:toolwindow.preview}}; until you send a preview, it asks you to click a ▶.

The window keeps showing the preview you sent while you work in other files. Clicking the ▶ of another preview in the same file switches to it quickly; a preview from another file starts afresh. If you close the file, its preview stays as it was.

## The preview toolbar

| Control | What it does |
|---|---|
| **Preview picker** | Chooses which of the file's previews to show, by name. It says "No previews" when the file has none. |
| **Device picker** | Chooses the device the preview is shown on. It appears only when the profile offers more than one. The device you choose is remembered for the next previews you open. |
| **Dark / Light** | Shows the preview in dark or light appearance. |
| **Refresh** | Builds the preview again from scratch. |

A status line after the controls shows what went wrong when a build fails (the first line of the error).

## Live updates

The preview is built again when you save the file, and when you pause typing for a moment, so it follows your unsaved edits too. While it builds, the last picture stays on screen, dimmed, and a spinner under the toolbar says what's being built. When it's up to date, the dimming goes.

If the build fails (a compile error, or the preview crashing), the picture stays dimmed and the error's first line is shown in red in the toolbar. Fix the code and the preview builds again; use **Refresh** if it seems stuck or out of date.

## Interacting with a preview

The preview is live: clicks, drags and mouse movement over it go to the previewed view, so you can press its buttons and try it out.

## Previews and coding agents

A coding agent working in OxIDE can drive the Preview tool window too: list a file's previews, show one and wait for its build, pick the device and appearance, refresh it, and read whether it built or why it failed. You see the preview update as the agent works. See [Coding agents](doc:coding-agents#the-ides-own-tools-for-agents).
