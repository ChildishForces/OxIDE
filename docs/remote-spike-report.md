# Remote environments: the frame-streaming spike's report

For revisiting when S17 (remote development) or S18's Dev Containers come up (D-894). The question it answers is ADR 0023's Question 1: where OxIDE runs when the code is somewhere else. Option 1 for running containers (OxIDE's own Dev Container support over the `docker` CLI) is already decided (D-892).

## The question

When the project lives in a container, on a server or in WSL, the language servers, builds, runs, tests, the debugger, Git and the terminal must run *there*, against that machine's toolchain. Three ways were considered (ADR 0023):

- **A, a thin client.** The whole IDE runs where the code is, and the local app only draws it. This is how RustRover works.
- **B, a local UI and a small agent.** The app stays local, and a helper on the other side (`oxide-remote`) serves files and processes. VS Code and Zed work this way.
- **C, `docker exec` per process,** with the sources mounted: a cheap first step, but limited to local Docker.

The maintainer asked whether OxIDE could have a headless workbench (option A). Two ways to get one:

- **A1, separate the workbench's state from its widgets.** Measured: the workbench is 172k lines; 944 of its 3,713 functions take the widget tree; there are 828 direct widget reads, 564 of them of `EditorView`, because a file's text lives in its editor widget. This is a rewrite of most of the workbench, and every later feature would be built in two halves.
- **A2, stream frames.** All of OxIDE runs headless where the code is, unchanged, and what crosses the link is the host's boundary: input goes in, frames come out. OxIDE's frames are already compact display lists (two primitives, damage rects, scroll blits). The services (language servers, Git, the terminal, the debugger, the index) never touch the widget tree.

The spike tested A2.

## What was built

All of it is in the tree:

- **`oxide_render::remote`:** a `Scene` encoded and decoded, plus the glyph pixels each frame adds to the atlases. The client replays the server's uploads at the same texels and never rasterizes text itself.
- **`oxide_ui::remote`:** the messages. Input travels as resize, mouse, scroll, keys (as keystrokes and text), IME text, menu actions and modifiers. Each frame has a header with its damage, its blits, the last input it includes and its paint time.
- **The host's serve mode** (`OXIDE_SERVE=addr`): it runs the first window for one TCP client. It paints as a live window does and sends what changed instead of rendering it.
- **`View::remote_key`:** keys reach the keymap, since winit's key events can't be made.
- **`spikes/remote-spike`:** the thin window. It also runs headless and from a script, and prints its measurements. How to run it is in its README.

## Results

**Scenario:** the `axum-service` fixture with rust-analyzer. The script runs Go to File, types 22 characters, opens `Cargo.lock`, scrolls 120 steps of 24 px down and back, then idles. The server ran in a Linux container (arm64, Debian bookworm, OrbStack), and the client ran on the Mac, over TCP through OrbStack's port forward.

### Linux

- **It builds unchanged:** the whole app built for Linux in 2 min 55 s from cold on 16 cores, 54 s incrementally.
- **What it needs to run:** an X server (Xvfb), `libxkbcommon-x11` and a Vulkan driver (Mesa's software lavapipe). It renders correctly there, text and icons included.
- **One Linux bug, found and fixed (D-893):**
  - The settings watcher also watches the themes folder, and Linux's inotify reports file reads.
  - Reading the themes counted as a change, so the theme was applied again and everything repainted, every frame: 21% CPU and about 120 KB frames, endlessly.
  - Access events are now ignored. macOS's FSEvents doesn't report reads, which is why this never showed there.
- **The stripped binary:** 151 MB, 46 MB gzipped.

### Streaming, Linux server

| | Median | p95 | Worst |
|---|---|---|---|
| A key, input to frame arrival | 2.5 ms | 4.2 ms | 9.9 ms |
| A scroll step, input to frame arrival | 1.0 ms | 1.5 ms | 3.2 ms |
| A menu action, input to frame arrival | 8.5 ms | | |
| Server paint, a frame | 0.7 ms | 1.9 ms | 22 ms |
| A key's frame | 39 KB | 56 KB | 147 KB |
| A scroll step's frame | 90 KB | 97 KB | 104 KB |
| The server's own frames (caret blink, results) | 1.8 KB | 41 KB | 229 KB |
| A key's frame, LZ4 | 9.6 KB | 13 KB | 25 KB |
| A scroll step's frame, LZ4 | 10 KB | 12 KB | 15 KB |

- **Over the whole run:** 753 frames in 78 s, 29 MB.
- **LZ4:** compressing a frame took 0.1 ms; continuous scrolling at 60 Hz would be under 1 MB/s.
- **Idle server:** about 0.4% CPU (3 ticks in 8 s), with the caret blinking; 200 MB resident.
- **Mac server, same machine without a container:** keys 1.7 ms (median), scrolls 1.0 ms, 37 KB a frame on average.

### What the bytes are

A scroll's damage is about 12% of the window: the strip scrolled in, the minimap and the scrollbar. Most of a scroll frame, though, is the minimap redrawn whole as its viewport marker moves: about 900 of the frame's 980 quads. Quads are 64 bytes and highly repetitive, which is why LZ4 shrinks frames 4 to 9 times. Moving the minimap's marker into a layer of its own, or caching the minimap's quads on the client, would cut scroll frames further.

## What wasn't measured

- **A real network link.** Every key would add the round trip, perhaps 20 to 50 ms on a typical SSH link, where B would type locally. RustRover's thin client has the same problem and predicts typing locally. Measuring it needs a run with added delay, for example `tc netem` in the container.
- **A live client window.** The screen was locked, so the client ran headless and its times stop at a frame's arrival. Its own draw and present add up to one frame (8 ms at 120 Hz).
- **The native parts.** These aren't streamed yet:
  - secondary windows (Settings, Find in Files);
  - the menu bar and its validation;
  - the clipboard, file dialogs, drag and drop;
  - IME marked text;
  - the terminal's raw keys;
  - cursor shapes, the window title, accessibility;
  - surfaces (previews, images);
  - more than one project window.
- **A no-display mode.** The host's `Cx` holds a winit window, so the backend needs an X server today.

## Reading

**For containers, and WSL or a LAN:** streaming costs a few milliseconds a key and little bandwidth with LZ4. It keeps OxIDE whole: the IDE runs next to the code without an `Environment` refactor or path mapping, and everything (indexing, Git, the debugger, the terminal) behaves as it does locally.

**Where the cost moves:** to a no-display mode, to proxying the native parts listed above, and to shipping a 46 MB backend into each container.

**SSH over a slow link:** this is where it hurts. B's local typing, or local echo added to A2, is the answer there, and that choice can wait for S17.

## If A2 is chosen later

1. A no-display host mode: `Cx` without a winit window, wakes through a channel, no X server.
2. The native parts proxied: secondary windows as frames of their own, the menu bar (its titles, keys and validation sent to the client), the clipboard both ways, file dialogs drawn by OxIDE or the client's, IME, terminal keys, cursor shapes, the title, accessibility (AccessKit updates are serializable).
3. LZ4 on the wire; the minimap's marker in a layer of its own.
4. The backend shipped: a Linux build for x86-64 and arm64, copied into the container on first connect and cached by version.
5. The Dev Container flow on top (ADR 0023's plan, steps 2 to 6).

## Files

- ADR 0023: [`adr/0023-remote-environments-and-dev-containers.md`](adr/0023-remote-environments-and-dev-containers.md)
- Decisions: D-892 (how containers run; the spike), D-893 (results), D-894 (deferred; Docker integration first)
- Code: `crates/oxide-render/src/remote.rs`, `crates/oxide-ui/src/remote.rs`, the host's `serve`, `spikes/remote-spike/`
