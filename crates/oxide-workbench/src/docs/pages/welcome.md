---
id: welcome
title: OxIDE documentation
group: Start
order: 1
summary: What OxIDE is, how this documentation is organized, and how to search it or ask an agent about it.
---
OxIDE is an IDE in the spirit of IntelliJ, written from the ground up in Rust: native, fast, with no web view or virtual machine in the way. Its keys, menus and tool windows follow IntelliJ's on macOS, so most of what your hands already know works here.

## How this documentation is organized

- **Start** gets you from opening a project to finding your way around.
- **Editing**, **Navigation**, **Tool windows**, **Version control** and **Run and debug** cover the IDE's features, one page each.
- **Agents** covers coding agents working inside OxIDE.
- **Languages** explains languages and profiles, with a page for each profile's tools.
- **Customizing** covers settings, appearance and the keymap.
- **Plugins** is for people writing plugins: languages, inspections and actions.
- **Reference** lists every action and shortcut, every setting, every language and every run configuration type. These pages are made from what's installed, so they always match your OxIDE.

Shortcuts on these pages are the ones in effect: if you change one in the [keymap](doc:keymap), the pages change with it.

## Finding your place on a page

On the right, **On this page** lists the page's sections. Click one to go to it; the one you're reading is marked as you scroll. It shows on pages with a few sections when the window is wide enough.

## Searching

Type in the field at the top of the sidebar: the sidebar keeps the pages that match, and the page shows the sections that match best, each with the line that matched. Press Enter to open the first one. Every word you type has to match, so add a word to narrow the results.

## Asking an agent

Coding agents can read this documentation too, so you can ask one "how do I compare two branches in OxIDE?" and get an answer from these pages. Agents running inside OxIDE can read it already; an agent in a terminal needs one line of setup. See [Ask your agent about OxIDE](doc:agents-and-docs).

## Opening this window

Open the documentation from **Help ▸ OxIDE Documentation**. You can also find it with {{action:ide.findAction}}: type "documentation".

## License

OxIDE is open source, under the [Apache License, Version 2.0](https://www.apache.org/licenses/LICENSE-2.0). **OxIDE ▸ About OxIDE** says so. The app carries the license, its notice and the licenses of the third-party software it includes: on macOS, `LICENSE`, `NOTICE` and `THIRD-PARTY-NOTICES.txt` in `OxIDE.app/Contents/Resources`.
