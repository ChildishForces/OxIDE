<div align="center">

<img src="docs/images/oxide.png" alt="OxIDE's icon" width="128">

# OxIDE

**An IDE in the spirit of IntelliJ, written from the ground up in Rust.**<br>
Native and fast, with no web view or virtual machine in the way.

[![Latest release](https://img.shields.io/github/v/release/ChildishForces/OxIDE?label=release&color=f5a524)](https://github.com/ChildishForces/OxIDE/releases/latest) [![macOS 14 or later, Apple Silicon](https://img.shields.io/badge/macOS_14+-Apple_Silicon-555?logo=apple)](#install) [![License: Apache 2.0](https://img.shields.io/badge/license-Apache_2.0-3771e1)](LICENSE)

### [Download for macOS](https://github.com/ChildishForces/OxIDE/releases/latest)

[Install](#install) · [Features](#features) · [Languages](#languages) · [Coding agents](#coding-agents) · [Plugins](#plugins) · [Contributing](#contributing)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="crates/oxide-workbench/src/docs/images/main-window.dark.png">
  <img src="crates/oxide-workbench/src/docs/images/main-window.light.png" alt="OxIDE editing a Rust web service: the Project tool window, the editor with inlay hints and usages, and the run widget" width="900">
</picture>

</div>

## Why OxIDE

- **It works the way you do.** The shortcuts, menus, tool windows and refactorings follow IntelliJ's on macOS. Coming from VS Code or a JetBrains IDE, you can import your settings and keymap.
- **It's native.** OxIDE draws its whole interface on the GPU, up to 120 frames a second, and uses almost no CPU when you aren't doing anything.
- **It's a whole IDE.** Refactoring, a debugger, a test runner, version control, a terminal and an HTTP client are built in, and some forty languages work out of the box or with their usual language server.
- **Coding agents are part of it.** Run Claude Code, Codex, Gemini CLI or opencode inside the IDE, and review each change they make.
- **It's open source,** under the Apache License 2.0.

> [!NOTE]
> OxIDE is an early release: it's ready to try on real projects, but expect rough edges. It runs on Macs with Apple Silicon. Windows and Linux versions are planned.

## Install

1. Download the `.dmg` from the [latest release](https://github.com/ChildishForces/OxIDE/releases/latest). It's signed and notarized by Apple.
2. Open it and drag **OxIDE** to **Applications**.
3. Start OxIDE and choose **Open** to pick a project folder.

You need macOS 14 or later on Apple Silicon. OxIDE doesn't update itself yet: to hear about new versions, choose **Watch ▸ Custom ▸ Releases** at the top of this page.

**To open projects from a terminal,** choose **Tools ▸ Create Command-line Launcher…** in OxIDE. Then `oxide ~/code/my-service` opens a folder, and `oxide src/main.rs:42` opens a file at a line.

<details>
<summary><b>The tools your languages need</b></summary>
<br>

OxIDE uses the compilers and language servers you have installed:

| For | Install |
|---|---|
| Rust | [rustup](https://rustup.rs), then `rustup component add rust-analyzer` |
| Swift | Xcode |
| JavaScript and TypeScript | Node, Bun or Deno, and TypeScript in your project |
| Java, Kotlin and Groovy | A JDK |
| C# | The .NET SDK |
| Other languages | The language's usual server, on your `PATH` |
| Version control | Git, Jujutsu or Lore, whichever your project uses |

</details>

## Features

| Area | What you get |
|---|---|
| **Editing** | Multiple carets, folding, sticky lines, a minimap, inlay hints, live templates, spelling and grammar, and Local History |
| **Code insight** | Completion that adds imports, Quick Documentation, inspections with quick fixes, Call Hierarchy, and going to declarations, implementations and usages |
| **Refactoring** | Rename, Extract, Inline, Change Signature and Move |
| **Search** | Search Everywhere for files, symbols, actions and text, and indexed Find in Files |
| **Run and debug** | Run configurations, tests and coverage, and a debugger with conditional breakpoints, watches, a memory view and disassembly |
| **Version control** | Commits, branches, the log, blame, stashes and a merge tool for Git, with support for Jujutsu and Lore, and GitHub pull requests in the IDE |
| **Tools** | A terminal with tabs and splits, an HTTP client, diagrams, and live previews of SwiftUI views and shaders |
| **Make it yours** | Light, dark and custom themes, keymaps from other editors, VoiceOver support, and voice input that runs on your Mac |

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="crates/oxide-lang-swift/docs/images/swiftui-preview.dark.png">
        <img src="crates/oxide-lang-swift/docs/images/swiftui-preview.light.png" alt="A SwiftUI view in the editor, with its live preview on an iPhone beside it">
      </picture>
      <p align="center"><b>Live previews</b> beside the code</p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="crates/oxide-workbench/src/docs/images/pull-request-page.dark.png">
        <img src="crates/oxide-workbench/src/docs/images/pull-request-page.light.png" alt="A pull request open in OxIDE: its description, timeline, reviewers and labels">
      </picture>
      <p align="center"><b>Pull requests</b> without leaving the IDE</p>
    </td>
  </tr>
</table>

The full documentation comes with the app: choose **Help ▸ OxIDE Documentation**.

## Languages

Rust is the flagship. These languages also have their build tools, packages and project setup built in:

| Language | Works with |
|---|---|
| **Rust** | Cargo |
| **Swift** | Swift Package Manager and Xcode |
| **JavaScript and TypeScript** | Node, Bun and Deno |
| **Python** | uv, Poetry and pip |
| **Go** | Modules and workspaces |
| **Java, Kotlin and Groovy** | Gradle and Maven |
| **C#** | .NET solutions and NuGet |

<details>
<summary><b>And many more</b></summary>
<br>

- **Programming:** C, C++, Ruby, Lua, Perl
- **Web:** HTML, CSS, SCSS, LESS, Svelte, Vue, Astro, GraphQL
- **Data and configuration:** JSON, TOML, YAML, XML, CSV, SQL, Protocol Buffers, Terraform and HCL, Nix, INI, `.env`, EditorConfig
- **Scripts and builds:** Bash, PowerShell, Windows batch, Dockerfiles, Makefiles, justfiles, Bazel and Starlark
- **Documents:** Markdown with Mermaid and PlantUML diagrams, reStructuredText, patches, `.http` requests
- **Graphics:** WGSL, GLSL and Metal shaders

</details>

## Coding agents

Claude Code, Codex, Gemini CLI, opencode, or any agent that speaks the [Agent Client Protocol](https://agentclientprotocol.com) can work inside OxIDE. Turn one on in **Settings ▸ Tools ▸ AI Agents**. You can:

- attach files, commits and pictures to a message;
- approve what an agent asks to do, and answer its questions;
- review each change, leave notes on it, or undo it;
- run sessions side by side, each in its own Git worktree.

Agents can use the IDE too: its inspections, refactorings, builds, tests and debugger are tools they can call.

Apps for iPhone, iPad and Android for following and answering your agents away from your desk are on their way. They aren't in the App Store or on Google Play yet.

## Plugins

Plugins can add languages, commands, inspections, keymaps and themes. They run in a sandbox, with no access to your files or network. [Writing a plugin](docs/plugins.md) shows how to make one, and [`plugins/`](plugins) has examples.

## Help and feedback

- **Found a bug or missing something?** Choose **Help ▸ Submit a Bug Report…** or **Help ▸ Submit Feedback…** in OxIDE, or [open an issue](https://github.com/ChildishForces/OxIDE/issues/new/choose).
- **Found a security problem?** Report it privately: see [`SECURITY.md`](SECURITY.md).
- **Wondering what's next?** See the [roadmap](ROADMAP.md).

## Contributing

Bug reports, documentation, languages and code are all welcome. [`CONTRIBUTING.md`](CONTRIBUTING.md) covers building OxIDE and sending a change, and the [architecture guide](docs/contributing/architecture.md) shows how it's put together. Please follow the [code of conduct](CODE_OF_CONDUCT.md).

## License

OxIDE is licensed under the [Apache License 2.0](LICENSE). The app includes the licenses of the third-party software it uses. The OxIDE name and logo are reserved: [`TRADEMARKS.md`](TRADEMARKS.md) says how you may use them.
