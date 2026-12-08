OxIDE — alpha

Thanks for trying OxIDE. This is an early build: expect rough edges, and
please report what you hit.

Install: drag OxIDE to Applications. Open it, then File ▸ Open… to open a
project folder (it reopens your last one next time). From a terminal,
`/Applications/OxIDE.app/Contents/MacOS/oxide <folder>` opens a folder too.

OxIDE doesn't bundle languages' tools. For code insight and running code,
have them installed as you normally would:
  - Rust: rustup with rust-analyzer (`rustup component add rust-analyzer`)
  - Swift: Xcode
  - TypeScript/JavaScript: Node (or Bun, or Deno); for code insight, the
    project's TypeScript 7, or typescript-language-server
  - Git, for version control

Requires macOS 14 or later on Apple Silicon. There are no automatic
updates yet: new builds come as a new download.

OxIDE is open source under the Apache License, Version 2.0 (License.txt).
The licenses of the third-party software it includes are in
OxIDE.app/Contents/Resources/THIRD-PARTY-NOTICES.txt.
