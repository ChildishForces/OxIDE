# ADR 0015: Live previews in an OxIDE pane, made out of process

- **Status:** accepted (maintainer, 2026-11-25): macOS previews first, then the iOS Simulator behind the same pane; interactive, rebuilt on save or a pause in typing; each the recommended option. Logged as D-331 (the plan) and D-333 (the platform).
- **Builds on:** D-070/ADR 0006 (platform crates name no tool), D-316 (a file's preview beside its editor), D-065 and ADR 0014 (tools we don't own run out of process).

## Context

The maintainer asked for SwiftUI's `#Preview` macros "with a panel encapsulated in process simulator". Xcode's previews come from private frameworks tied to Xcode (`PreviewsPipeline`, `PreviewsMessagingHost`, …) and OpenIDEA has none, so OxIDE builds its own. The pane must show a view that's running, take clicks and keys, and build again as the code changes, without a webview and without blocking the UI thread.

## Decision

1. **The platform shows; the profile makes.** The workbench has a generic live preview: markers in the gutter, a pane with a picker and a canvas, and a `PreviewSession` trait (frames, status, input, refresh, which preview, appearance). A profile contributes how to find a file's previews and how to start a session. The platform names no language or tool (`profile_boundary.rs`).
2. **Frames are a surface.** The session writes RGBA frames into an `oxide_render::Surface` from any thread; the renderer uploads only what changed and draws it as a new primitive (rendering.md §2.1). No window embedding: the frames come from a process we control, so the same pane later shows an iOS Simulator's screen.
3. **Out of process.** What renders the preview runs in its own process (Swift: a host the profile builds per toolchain, loading the previewed code as a library), so a crash, a hang or a slow build never touches the IDE. Input goes to it as `SurfaceInput` in the frame's points.
4. **Liveness: rebuilt, not hot-reloaded.** After a save, Refresh or a 1 s pause in typing, the session builds again; the old frame stays (dimmed) until the new one arrives. State resets on a rebuild. Hot reload (swapping code in a running view) was offered and not chosen.

## Consequences

- One mechanism for every future preview (Compose, Flutter, a web view's screenshots): a profile writes a session.
- The renderer has a third kind of image source besides atlases; its cost is measured per frame (D-333) and it only uploads changed rects.
- Previews are as good as the profile's build: the Swift one needs a build that can load the previewed file's private views (phase 4's spike decides how).
