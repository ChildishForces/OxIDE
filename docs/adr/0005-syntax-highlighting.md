# ADR 0005: Syntax highlighting

- **Status:** accepted (maintainer, 2026-11-21): **option A**, tree-sitter for syntax plus LSP semantic tokens for meaning, with user grammars loadable as WASM. Logged as D-072.
- **Builds on:** D-070 (Language Profiles), D-065/D-068 (language servers over LSP), D-043 (WASM plugins)

## Context

The maintainer's requirements (2026-11-21):
1. **Quality on a par with the IntelliJ platform.**
2. **Extensible:** people can add a language later (their own LSP plus highlighting) without us shipping code.
3. **Prefer existing standards** over our own formats; lean towards Rust where that doesn't conflict. Writing our own lexers is ruled out: "building a lexer is no small feat."

IntelliJ's quality comes from two layers:
- a **lexer and parser** per language, giving fast, exact colouring of keywords, strings and comments, plus the structure for folding, brace matching and extend-selection;
- **semantic annotators** that colour by meaning (a mutable variable, a trait, a macro, an unsafe call, a static).

Any choice needs both layers. The semantic layer has a standard: **LSP semantic tokens** (rust-analyzer and TypeScript's servers provide rich ones). So the real choice is the **syntax layer**.

## Options for the syntax layer

### A. tree-sitter (recommended)
- **What:** an incremental parsing library with a grammar for nearly every language. It's the de facto standard: Neovim, Helix, Zed, GitHub, and Emacs 29+. Highlighting is defined by `highlights.scm` query files, a standard format that ships with each grammar.
- **Quality:**
  - a real syntax tree, re-parsed incrementally on each edit (typically well under a millisecond);
  - exact colouring of nested languages (format strings, doc comments, SQL in strings) via injections;
  - the same tree also gives **folding, extend/shrink selection (⌥↑/⌥↓), indentation, outline and bracket matching**: IntelliJ features that a regex highlighter can't provide.
- **Extensibility:**
  - users add a language as a grammar built to **WebAssembly** plus its query files, loaded at runtime through tree-sitter's `wasm` feature (wasmtime, the engine our plugins already use, D-043);
  - no native code from third parties: that's Zed's extension model;
  - a Language Profile contributes `{grammar, queries, LSP command}`.
- **Cost: a C runtime.** The tree-sitter core is a small C library (MIT), and built-in grammars are generated C. That breaks "pure Rust" and needs an exception logged. It's mature and widely used, with no unsafe build steps beyond `cc`.

### B. TextMate grammars via `syntect` (pure Rust)
- **What:** regex-based grammars (`.tmLanguage`/`.sublime-syntax`), the standard behind VS Code, Sublime Text and IntelliJ's own TextMate support. `syntect` is pure Rust with its `fancy-regex` backend.
- **Quality:** good token colouring, but line-by-line regex states with **no syntax tree**. So there's no structural folding, extend-selection or reliable indentation from it; those would need another source (LSP folding ranges and selection ranges cover some). It's slower on large files and on pathological lines.
- **Extensibility:** excellent. Thousands of existing grammars, and they're plain data (no code).
- **Cost:** none for purity. Weaker structure, and slower.

### C. Our own lexers per language (IntelliJ's approach)
Ruled out by the maintainer: too much work per language, and not a standard.

## Recommendation: A, tree-sitter plus LSP semantic tokens, grammars loadable as WASM

- **Layering, as IntelliJ does it:**
  - tree-sitter colours instantly as you type (syntax);
  - the language server's semantic tokens refine it once they arrive (meaning);
  - a stale semantic layer never hides fresh syntax colours.
- **Profiles contribute it:** the Rust profile ships the Rust grammar, queries and rust-analyzer; the TypeScript profile does the same with its own grammar and server.
- **Built-in grammars compiled in; user grammars as `.wasm`** under the plugin sandbox rules (D-043).
- **Themes map capture names** (`@keyword`, `@function.method`, `@variable.mutable`, …) to colours, importing IntelliJ `.theme.json`/colour schemes later.
- **The C runtime is the one exception**, scoped to the syntax layer and logged.

If keeping pure Rust matters more than structure, B is the fallback; LSP folding and selection ranges would then fill part of the gap.

## Consequences (if A)

- A new crate, `oxide-syntax`: parsing on the analysis side (off the UI thread), incremental edits fed from the buffer's change log (D-068), and highlight spans by line for the editor.
- The editor's highlighter interface moves from `Fn(&str) -> spans` per line to spans from the syntax layer and the semantic layer, merged.
- A spike measures: parse and incremental re-parse time on large Rust and TypeScript files, highlight latency per keystroke, memory, and WASM-grammar load time.
