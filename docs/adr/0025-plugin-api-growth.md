# ADR 0025: Growing the plugin API: capabilities, versions, and host-drawn prompts

- **Status:** accepted (maintainer, 2026-12-12, D-1797084764). Each choice was the recommended option: capabilities declared and consented (A1), one interface per feature exported optionally (B1), host-drawn prompts now (C1). Proposed in D-1797045893.
- **Builds on:**
  - ADR 0018 (the plugin API, v1: language packs, inspections and actions; one language API, two loaders);
  - D-043 (WASM components on wasmtime, sandboxed);
  - D-061 and D-565 (plugin UI is a declarative widget tree rendered by the host);
  - D-379 (consent before running a program a plugin names);
  - D-710 (the inspections' catalogue, severities and suppression).

## Context

v1 lets a plugin add a language as data, and run code in two places only: `inspect(path, text)` and `run-action(file, selection)`. The code sees the one file it's handed and can only call `host.log`. Built-in languages use about 55 kinds of contribution (`LanguageContributions`) plus a whole profile (`LanguageProfile`); plugins reach about 10 of them.

IntelliJ, the reference, gives plugins everything: PSI, the virtual file system, indexes, the project model, processes, the network and Swing. It has no sandbox, and trust comes from the marketplace's review and signing.

The gaps (in `ROADMAP.md` ▸ Plugins, in the order proposed) fall into three kinds:

1. **More of what v1 already does:** quick fixes on problems, plugin inspections in Settings ▸ Editor ▸ Inspections, actions with richer context and more places, plugin settings, and contributions that are already data (file types, live templates, debug adapters, coding agents). These need no new capability.
2. **Code that reads more than one file's text:** syntax trees, the project's files, events (a file saved, a commit about to be made). Language features in code (completion, inlay hints, line markers, documentation) and profiles (detecting a project, syncing it) follow from these.
3. **Code that reaches outside the sandbox:** running a program other than a language server (run configurations, a build tool), the network, writing files.

ADR 0018 named the next steps but not how to grant capabilities or how the WIT grows. Both shape every later plugin and become a public contract once published, so the maintainers should choose them now.

## A. How a plugin is granted capabilities beyond the sandbox

- **A1. Declared and consented per capability (recommended).** The manifest lists what the code may do, for example:

  ```toml
  [capabilities]
  read = "project"              # its project's files, read only
  run = ["cargo", "zig"]        # programs it may start (looked up as servers are)
  network = ["api.example.com"] # hosts, through oxide-net
  ```

  The host grants each through WIT imports. A plugin that doesn't declare a capability can't call it: the import traps or returns an error. On first use, OxIDE asks once with the full list, as D-379 asks before running a server, and keeps the answer with the plugin's version. Reading the project is granted without asking, since it's what an IDE plugin does and doesn't leave the machine. Running programs, the network and writing outside the project ask.
- A2. All or nothing: trusting a plugin trusts it with everything, as IntelliJ does. This is simpler to build and to write plugins for, but the sandbox stops meaning anything once a plugin is trusted, and every plugin has to be trusted to do anything useful.
- A3. No capabilities: plugin code stays pure, with the host doing all I/O for it (handing in files, running the programs the manifest declares). This is the safest option, but run configurations, test readers and project sync each need a host feature made for them, and the API grows slowly.

**Why A1:** it keeps D-043's sandbox meaningful while unblocking §2 and §3, the consent dialog already exists, and a user can see what a plugin may do before allowing it.

## B. How the WIT grows

- **B1. One interface per feature, exported optionally (recommended).** `oxide:plugin@1.x` defines interfaces (`inspector`, `actions`, `annotator`, `completion`, …). A component exports the ones it implements, and the host instantiates it against whichever exports it has, checking them when it loads. Adding a feature is a new interface, and old components keep working untouched. Types and imports stay in shared interfaces and grow only by new types and new functions: an existing record, enum or function never changes shape, since a component built against it wouldn't link. A breaking change is `@2.0.0` alongside `@1`.

  v1's world `plugin` exports `inspect` and `run-action` at its root, not through interfaces. It stays bound as it is: the host keeps its `bindgen!` world for `plugin` beside the new features' bindings, so components built for 1.0 keep their inspections and actions with no adapter and no rebuild. New features never add exports to `plugin`.

  The types `plugin` reaches (`problem`, `severity`, `action-context`, `action-result` and `edit`) are frozen at their 1.0 shape: no field, case or parameter added, removed or changed. A feature needing more (a problem with quick fixes, an action with every caret) gets new types and its own world or interface, and the old ones stay as they are. Freezing is recommended over the alternative, a separate copy of the 1.0 types bound only for `plugin`: that would keep two definitions of the same names in step by hand, and gains nothing while nothing in 1.x changes them. A change to these types is `@2.0.0`.
- B2. One world, versioned as a whole (`@1.1.0`, `@1.2.0`, each a superset). The host keeps bindings for every published world and matches a component to one. That's simple for one or two versions, but every plugin must implement or stub every export of its world, and the host carries a binding per version.
- B3. One generic export (`call(name, json) -> json`): never breaks, but loses WIT's typing and documentation, which is what makes components pleasant to write.

**Why B1:** it fits ADR 0018's "a plugin without one returns nothing" spirit without stubs, keeps typed interfaces, and lets each feature ship in its own PR.

The manifest gains `oxide = ">=0.3"`, the OxIDE versions it works with (IntelliJ's `since-build`). The host refuses a plugin outside that range and says why in Settings ▸ Plugins.

## C. Plugin UI before the component API (D-061)

- **C1. Host-drawn prompts now, widgets later (recommended).** A `ui` import offers what needs no layout: a notification with action buttons, a text prompt, a choose-from-list popup, and progress for a long call. The host draws them with its own widgets and theme. Tool windows and panels wait for D-061's ADR.
- C2. Wait for D-061 and offer nothing until then. That's a cleaner single API, but plugins can't ask the user anything in the meantime.
- C3. Let plugins return HTML or Markdown to show in a panel. Rejected: it's a second UI model beside the declarative one D-061 calls for.

**Why C1:** these prompts are what most actions need (IntelliJ's `Messages`, `JBPopupFactory`), and they don't constrain D-061's design.

## Consequences

- With A1, B1 and C1: §1 of `ROADMAP.md`'s list needs no further decision, §2 needs A1's `read`, §3 needs B1, and §4 and §5 need A1's `run` and `network`.
- The host links features by what a component exports: `host.rs` keeps v1's `plugin` world binding (`inspect`, `run-action`) and adds a binding per feature, with a shared linker and one compiled component.
- Dynamic load and unload (no restart) is separate work: the language API's `&'static str`s are leaked per run today (D-378), and that has to change first.
- Plugins extending other plugins (IntelliJ's extension points defined by plugins) stay out of scope until a plugin needs one.
