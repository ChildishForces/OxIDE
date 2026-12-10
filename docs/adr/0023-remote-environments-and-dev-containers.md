# ADR 0023: Remote environments and Dev Containers

- **Status:** Question 2 decided: option 1, OxIDE's own Dev Container implementation over the `docker` CLI (maintainer, 2026-12-02, D-892). Question 1 deferred (D-894): the spike's findings are in [`remote-spike-report.md`](../remote-spike-report.md), for revisiting with S17 or the Dev Container flow; Docker integration is built first. Before that, the maintainer asked whether OxIDE can have a headless workbench (option A); a spike measures A's frame-streaming form (A2) before they choose between it and B (D-892). Proposed 2026-12-02. Covers S18 (Dev Containers and Docker) and the part of S17 (remote development) that S18 rests on: how OxIDE splits between the local window and the machine the code lives on.
- **Builds on:** D-581, D-582 (the roadmap: S17 and S18 each start with an ADR), D-444 (the Terminal's SSH tabs), D-397 and D-398 (Dockerfile, Compose and `devcontainer.json` as languages), D-767 (`oxide-net`, the one HTTP client), ADR 0021 (languages own their tooling).

## Context

The maintainer asked for Dev Containers next. RustRover's feature (GAPS.md §7):

- **Starting one:** a gutter action on `devcontainer.json` ("Create Dev Container and Mount Sources…" / "…and Clone Sources"), or the welcome screen with a local `devcontainer.json` or a Git URL, on local Docker or Docker over SSH.
- **What it does:** builds the image (Dockerfile, image or Compose; Features; lifecycle commands), starts the container and opens the project *inside* it. The terminal, builds, runs, tests, the debugger, language servers and Git all run in the container, against the container's toolchain.
- **Around it:** Services ▸ Docker (containers, images, logs), container registries, and the recent containers list (keep, stop, rebuild).

Today, everything in OxIDE assumes the project is on the local disk, and every process is a local child:

- **Language servers** (`oxide-lsp`): a local process over stdio, given local paths and `file://` URIs.
- **The Terminal:** local PTYs (plus D-444's `ssh` tabs).
- **Runs, builds, tests:** local processes from run configurations (`src/run.rs` in each language).
- **Debugging** (`oxide-dap`): a local adapter, which starts the debuggee locally.
- **Files:** read, written and watched on the local disk; Find in Files' trigram index reads them all.
- **Git:** gitoxide reads `.git` in-process; writes run the local `git`.

So "open the project inside a container" is two questions: **where each of those runs** (the split, shared with SSH and WSL in S17), and **how a container is built and run**.

## Question 1: the split

### A. Thin client, OxIDE's backend in the container (RustRover's way)

The whole workbench (analysis, editors' state, index, Git, processes) runs headless in the container; the local app draws what the backend sends and sends input back.

- **For:** everything runs next to the code; a slow link only carries UI. Exactly RustRover / JetBrains Gateway.
- **Against:** OxIDE has no headless workbench: the workbench *is* a widget tree drawn by one process. Splitting it means a UI protocol through every widget (the editor, trees, popups, the terminal) and shipping a Linux build of OxIDE's backend into every container and server. Many months before the first container opens; it would also change how every later feature is built.

### A2. Thin client by streaming frames (added after the maintainer's question)

Rather than splitting the workbench, the whole of OxIDE runs headless in the container, unchanged, and the host's boundary is what crosses the link: the local app is a thin window that forwards input (keys as keystrokes and text, mouse, scroll, IME) and draws the frames it gets back. A frame is already a display list of two primitives (instanced SDF quads, atlas glyph sprites) plus the backdrop blur, with damage rects and scroll blits; the backend sends the glyph bitmaps it adds to its atlas, so the client's atlas matches. The host already runs headless (snapshots).

- **For:** everything (language servers, Git, files, the index, the terminal, the debugger) runs next to the code with no `Environment` refactor and no path mapping; the closest to RustRover's model.
- **Against:** OxIDE must run on Linux (cross-platform by construction, never run there); a backend binary per architecture shipped into each container; typing waits for a round trip (nothing on a local container, noticeable over SSH); the host's native parts must be proxied: the menu bar and its validation, the clipboard, file dialogs, drag and drop, IME, popup windows, opening URLs, accessibility (AccessKit updates are serializable).
- **Measured where the workbench stands (for A):** 172k lines; 944 of its 3,713 functions take the widget tree; 828 direct widget reads, 564 of them of `EditorView` (a file's text lives in its editor widget). The services (`oxide-lsp`, `oxide-git`, `oxide-terminal`, `oxide-dap`, `oxide-index`) don't touch the tree. A model/view split is a rewrite of most of the workbench; A2 avoids it.
- **Spike (D-893):** `spikes/remote-spike` streams OxIDE from a Linux container to a window on the Mac.
  - **Latency:** keys take 2.5 ms (median) from input to the frame's arrival, scrolls 1.0 ms.
  - **Size:** 39 KB a key's frame, 90 KB a scroll step's; about 10 KB each with LZ4, which takes 0.1 ms.
  - **Cost on the server:** about 0.4% CPU idle; the stripped binary is 151 MB.
  - **The Linux port:** it builds unchanged and runs under Xvfb; one Linux bug was found and fixed (a watcher seeing reads as changes).
  - **Not measured:** a real network link, where each key adds the round trip; also the native parts, which still need proxying.

### B. Local window, a small OxIDE agent in the container (recommended before A2 was raised)

The app stays as it is. A small helper, `oxide-remote` (a static Linux binary, built for x86-64 and arm64, copied into the container or server on first connect), serves over one multiplexed stream on its stdio (`docker exec -i`, or `ssh` in S17):

- **files:** read, write, list, stat, watch (inotify);
- **processes:** spawn with stdio or a PTY, signals, exit codes;
- **heavier project-wide reads** where a round trip per file would be slow: Find in Files' search, Git's status and log (the agent runs `git` there).

The workbench gets an **environment** (`Environment`: local, or a remote one) that its process and file calls go through. Language servers, runs, the terminal, the debugger's adapter and `git` writes are spawned through it; paths are mapped between host and container (`/workspaces/app` ↔ the local folder) where sources are mounted.

- **For:** keeps OxIDE's architecture; the agent is small (no UI, no analysis); the same agent serves SSH and WSL in S17 with only the transport changed. VS Code's and Zed's remote modes work this way (a local UI, a remote server for files, processes and language servers).
- **Against:** editing reads and writes cross the link (fine for containers; noticeable on slow SSH); the agent's protocol must cover everything the platform does with files and processes; a path that a language prints (a compiler error, a stack trace) needs mapping.

### C. Local window, no agent: `docker exec` per process, sources mounted

Mount the sources from the local disk, so files stay local; spawn each process as `docker exec -i <container> …` and map paths.

- **For:** the smallest first step: no agent, no protocol. Language servers, runs and the terminal work in the container within weeks.
- **Against:** only covers local Docker with mounted sources: not Clone Sources (the code in a volume, the case Docker on macOS is fastest with), not Docker over SSH, not S17. File watching inside the container and the container's view of permissions are lost. It would be thrown away for B later.

**Recommendation after the spike: A2 for Dev Containers** (and WSL, and Docker on the same machine or a LAN), where the measured cost is a few milliseconds a key and the whole IDE runs next to the code unchanged. For SSH over a slow link, B's local typing is better. A2 could also gain local echo later (RustRover's thin client predicts typing), or SSH could use B. That choice belongs to S17 and needn't be made now.

**Recommendation before the spike: B.** It's the only option that serves both S17 and S18 without rebuilding OxIDE. C's mount-and-exec can be B's first milestone (the agent first does processes only, then files), so the first container opens early without a dead end.

## Question 2: how containers are built and run

### 1. OxIDE implements the Dev Container spec, through the Docker CLI (recommended)

OxIDE reads `devcontainer.json` (it's already a language) and does what the spec says: build or pull the image, apply Features (OCI artifacts fetched from their registries through `oxide-net`), create and start the container with the mounts, ports and environment, run the lifecycle commands (`onCreateCommand` … `postAttachCommand`), and substitute variables. It drives `docker` (build, create, start, exec, inspect, logs) as a process.

- **For:** as RustRover does it (no Node, no extra install); works with whatever `docker` is set up for: Docker Desktop, OrbStack, Colima, a remote Docker through `docker context` or `DOCKER_HOST` (Docker over SSH comes free), and Podman through its `docker`-compatible CLI. OxIDE controls progress, errors and cancelling.
- **Against:** the spec is big: Features (dependencies, install order, options), Compose-based configs, `userEnvProbe`, UID remapping. A first version covers images, Dockerfiles, Features and lifecycle commands; Compose follows.

### 2. The Dev Container CLI (`@devcontainers/cli`)

The spec's reference implementation (VS Code uses it): `devcontainer up` builds and starts everything, `devcontainer exec` runs commands.

- **For:** complete and correct from day one, Compose and all Features included.
- **Against:** needs Node and an `npm install`: OxIDE would ask the user to install it, or ship it; less control over progress and errors; still needs `docker` underneath.

### 3. The Docker Engine API (HTTP over the Docker socket)

OxIDE talks to the daemon directly, no `docker` binary.

- **For:** no CLI needed; structured events and progress.
- **Against:** `oxide-net` has no Unix-socket transport; image builds through the API (BuildKit) are hard; remote contexts and Podman compatibility need extra work. More code than 1 for little gain.

**Recommendation: 1.** Services ▸ Docker (containers, images, logs) and registries are built on the same `docker` calls.

## Where the code goes

- **`oxide-remote`** (new, platform): the agent binary and its protocol (files, processes, PTYs, watch, search). Names no tool.
- **The workbench:** `Environment`, with every process spawn and file access going through it; path mapping; a project window opened "in" an environment (its title bar says so, as RustRover's).
- **Docker and Dev Containers:** a tool, so not in the platform (`profile_boundary.rs`). In `oxide-lang-docker`'s tooling (`src/tooling/`), as ADR 0021 puts a build tool in its main language: the `devcontainer.json` gutter action, building and starting containers, Services ▸ Docker, registries. It hands the workbench an environment to open the project in.

## Plan if accepted (B and 1)

1. **Agent, processes:** `oxide-remote` with process spawning and PTYs over `docker exec -i`; the workbench's `Environment`; language servers, runs, the terminal and the debugger's adapter spawned through it; path mapping for mounted sources.
2. **Dev Containers from `devcontainer.json`, mounting the sources:** the gutter action and File ▸ Remote Development ▸ Dev Containers; image, Dockerfile and Features; lifecycle commands; build output in a tool window; the project window opened in the container.
3. **Agent, files and Git:** files, watching and search through the agent; Clone Sources (the code in a volume); Git through the agent.
4. **Welcome screen and Git URL, remote Docker:** from a Git URL; Docker contexts; the recent containers list (stop, rebuild, delete).
5. **Docker integration:** Services ▸ Docker (containers, images, logs, start and stop) and registries.
6. **Compose-based containers**, then S17's SSH and WSL on the same agent.

## Consequences

- Every place the workbench spawns a process or touches the project's files moves behind `Environment`. That is a broad change, but a mechanical one, and it is what S17 needs anyway.
- OxIDE ships a Linux binary (`oxide-remote`) for two architectures, cross-compiled in its build.
- Language crates' `run.rs` and tooling keep their rule (they run tools only there) but spawn through the environment they're given.
