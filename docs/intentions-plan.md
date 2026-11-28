# Intentions and code-sense conveniences for every major language: work plan (D-503)

**Status:** proposed, for Chris to review. Each chunk becomes its own piece of work, with its own decision entry and commit. Tick chunks off in the tables as they land.

## Context

Chris asked for IntelliJ-style conveniences: the small, safe rewrites and fixes that ⌥Enter offers. For example, in TypeScript:
- importing a symbol that has no import yet: `import` in an ES module, `require` in CommonJS;
- turning `const fn = () => {}` into `function fn() {}`, and back;
- reversing a condition, or a ternary.

He wants these for every major language: Rust, TypeScript/JavaScript, Go, Python, C#, Java, Kotlin, Swift and C++.

## Where we start

- **⌥Enter** (`editor.showIntentionActions`, `intentions.rs`, D-095) lists **only the language server's code actions**:
  - order: quick fixes first, then refactorings and source actions;
  - each with a badge;
  - `codeAction/resolve` is supported;
  - the edits are applied as one undo step per file.
- **OxIDE has no intentions of its own.** Plugins can contribute WASM *actions* (D-380), but those are commands with their own menu entries, not context-dependent ⌥Enter items.
- **The hierarchy markers (D-491) set a pattern worth reusing:** a language describes syntax in a `.scm` query, and the platform does the generic work. Plugins get it through their manifest.
- **What the servers already offer varies a lot** (to be confirmed live at the start of each chunk, marked `?` below):

| Server | Code actions today |
|---|---|
| rust-analyzer | ~150 assists: auto-import, invert if, flip binary expression, convert closure ↔ fn, extract, inline, fill match arms… The most complete |
| tsserver / TS 7 native | Quick fixes (add import, add missing members, fix spelling…) and some refactors (extract, convert to named function / arrow, move to file, template string, destructure…). No invert-if or flip-ternary. TS 7's coverage `?` |
| gopls | Fill struct, extract, inline call, organise and add imports, invert if `?`, split/join lines, fill switch… |
| Roslyn | Many: add using, invert if, convert to conditional, use expression body, introduce variable… |
| clangd | "Tweaks": extract variable/function, expand `auto`, swap if branches, define inline/outline, populate switch, add include… |
| sourcekit-lsp | Some syntactic refactorings (expand ternary, convert string concatenation, add/remove digit separators…) `?` |
| kotlin-lsp | `?` (IntelliJ-based, so possibly many) |
| pyright | Almost none (organise imports; no add-import fix) |
| our Java server | **None**: it doesn't implement `codeAction`, though IntelliJ has hundreds of intentions and quick fixes |

So there are two kinds of gap: **missing conveniences** (no server offers invert-if in TypeScript or Python), and **servers' features not reaching the user** (Java's IntelliJ intentions, perhaps settings or preferences that switch a server's actions on).

## Design

### 1. OxIDE's own intentions, driven by queries (platform)

A language ships `queries/intentions.scm`: captures that pick out the *shapes* an intention works on. The platform has the generic transforms; the language supplies a small **syntax table** for the bits that differ:
- how to negate (`!`, `not`);
- the comparison operators and their opposites (`==`/`!=`, `is`/`is not`);
- the boolean operators (`&&`/`and`);
- how to write a ternary, braces, string interpolation.

Shapes and their captures (final names settled in chunk P1):
- `@if` with `@if.condition`, `@if.then`, `@if.else` → **Invert if** (negate the condition, swap the branches), **Merge nested ifs**, **Add/remove braces**, **Split `&&` into nested ifs**.
- `@ternary` with `@ternary.condition`, `@ternary.then`, `@ternary.else` → **Flip ternary**, **Ternary ↔ if/else** (as an assignment or a return).
- `@binary` with `@binary.left`, `@binary.operator`, `@binary.right` → **Swap operands** (flipping `<` to `>`), **Negate with De Morgan** (for `&&`/`||`).
- `@declaration.function` / `@declaration.lambda` → **Function ↔ arrow/lambda** where the language has both.
- `@string.concat` → **Concatenation ↔ template/interpolation**.
- `@declaration.multi` → **Split / join declarations**.

The engine:
- finds the innermost shape at the caret (or covering the selection);
- builds each applicable intention's edits as text;
- runs on a worker, on the text on screen, like the hierarchy scan.

**Language-specific intentions** that don't fit a shape stay possible: `IntentionContribution` can also carry a Rust function `(text, caret, selection) -> Vec<Intention>`. Plugins get the query form through `[language.intentions]`.

**Every transform is a pure function**, text in and text out, tested on examples for each language. Edits are minimal: only the changed ranges are replaced, so carets, folds and markers elsewhere stay put.

### 2. ⌥Enter merges both (platform)

- **Merging:** OxIDE's intentions join the server's actions in one list.
- **Duplicates:** where both offer the same thing (rust-analyzer's "Invert if", say), the server's is kept, as it knows types and scopes. Duplicates are detected by an `id` each native intention declares (`invert-if`) mapped to the server's titles or kinds per language, else by title.
- **Order:** IntelliJ's: quick fixes, then intentions (native and server), then source actions.
- **Applying:** a native intention applies at once; it needs no `resolve`.
- **The bulb** (optional chunk P5): IntelliJ shows a bulb at the caret's line when something applies. It needs a cheap "anything here?" check (native: the shape scan; server: a code-action request after typing pauses, throttled).

### 3. Add import (platform helper + per language)

The TypeScript example ("`import` in ES modules, `require` in CommonJS") is mostly tsserver's job: its "Add import from …" fix follows the file's module system. OxIDE must:
- **Pass the preferences** that turn it on: `includeCompletionsForModuleExports`, `importModuleSpecifierPreference` and friends. Check that TS 7's native server honours them.
- **Verify both module systems:** a `.cjs` file or a `"type": "commonjs"` package gets `const { x } = require("./x")`; an ESM file gets `import { x } from "./x.js"`.

Where a server has no add-import fix (pyright), a platform helper does it:
1. ask the server's `workspace/symbol` for the unresolved name;
2. turn each match's file into a module path;
3. write the language's import statement (`from pkg.mod import Name`) where imports go (after the last import, or the module docstring).

The language supplies "module path for file" and "import statement" (and, for JS without tsserver, the CommonJS/ESM choice).

### 4. Java: IntelliJ's intentions and quick fixes through our server

Our IntelliJ server (`servers/intellij-lsp`) adds `textDocument/codeAction` and `codeAction/resolve`:
- **Listing:** IntelliJ's available intentions and quick fixes at the caret, via `ShowIntentionsPass`/`IntentionManager`, in a read action.
- **Applying:** run the intention on a copy (`IntentionPreviewUtils` / a light copy of the file), diff the result to LSP edits and send them back.

This gives Java IntelliJ's whole catalogue (add import, invert if, flip, replace with lambda, add `@Override`, implement methods, surround with try/catch…) at once. It is likely the single biggest win.

Kotlin's kotlin-lsp is IntelliJ-based too: check what it already offers before adding anything.

### 5. Surround With and Unwrap (platform + per language)

These are IntelliJ actions beside the intentions:
- **Surround With** (⌥⌘T): put the selected statements in `if`, `try/catch`, a loop or a block.
- **Unwrap/Remove** (⇧⌘Delete): remove the enclosing `if`, loop or `try`, keeping the body.

Each language has templates with a placeholder for the body. The platform re-indents the body and places the caret.

### 6. Postfix completion (optional, later)

IntelliJ's postfix templates (`expr.if`, `.not`, `.var`, `.return`, `.for`) belong with completion rather than ⌥Enter. They're listed here because they're the same kind of convenience. They'd be a separate plan if wanted.

## The catalogue

Who provides each intention:
- **S**: the server already offers it (to check, and to make sure it reaches ⌥Enter);
- **N**: OxIDE's own (query shapes, §1);
- **J**: from IntelliJ through our server (§4);
- **H**: the add-import helper (§3);
- **—**: not applicable.

| Intention | TS/JS | Rust | Go | Python | C# | Java | Kotlin | Swift | C++ |
|---|---|---|---|---|---|---|---|---|---|
| Add missing import / using / include | S (CJS/ESM checked) | S | S | H | S | J | S? | S? | S |
| Organise / remove unused imports | S | S | S | S | S | J | S? | — | S? |
| Invert if (swap branches) | N | S | S? / N | N | S | J | S? / N | N | S (swap branches) |
| Flip ternary / conditional | N | — | — | N | S? / N | J | — | N | N |
| Ternary ↔ if/else | N | S | — | N | S | J | S? / N | S? / N | N |
| Swap operands of a comparison | N | S | N | N | N | J | N | N | N |
| Negate with De Morgan | N | S | N | N | S? / N | J | N | N | N |
| Merge nested ifs / split `&&` | N | S | N | N | S? / N | J | N | N | N |
| Add / remove braces | N | S | — | — | S | J | N | — | N |
| Function ↔ arrow (`const f = () => {}` ↔ `function f() {}`) | S? / N | — | — | lambda ↔ def: N | expression ↔ block body: S | lambda ↔ anonymous class: J | expression ↔ block body: N | — | — |
| Concatenation ↔ template / interpolation | S? / N | — (`format!`: S) | — | f-string: N | interpolated string: S | J | string template: N | S? / N | — |
| Split / join declarations | N | — | N | — | S | J | — | — | N |
| Extract variable / function / constant | S | S | S | — | S | J | S? | S? | S |
| Inline variable / function | S | S | S | — | S | J | S? | — | — |
| Implement interface / add missing members | S | S | S? | — | S | J | S? | S? | S (override) |
| Fill switch / match cases | S? | S | S | match: N? | S | J | S? | S? | S |
| Convert `require` ↔ `import` | S | — | — | — | — | — | — | — | — |
| Add `@Override` / `override` / `#[must_use]`… | N (`override`) | S | — | `@override`: N | S | J | S? | N | N (`override`) |
| Surround With (if / try / loop) | N | N | N | N | N | N/J | N | N | N |
| Unwrap / Remove | N | N | N | N | N | N/J | N | N | N |

## Chunks

Sizes: **S** ≈ under half a day, **M** ≈ a day, **L** ≈ several days.

| # | Chunk | Size | Contents | Depends on |
|---|---|---|---|---|
| A0 | What servers offer | S | For each server, ask for code actions at a set of sample places (scripted, like the hierarchy checks) and record what comes back. Fill in the `?`s. Find settings or preferences that switch actions on (tsserver preferences, gopls analyses, rust-analyzer assists). No code changes, except preferences that are plainly missing | — |
| P1 | Intentions engine | M | `intentions.scm` captures, shapes, the syntax table, `IntentionContribution` (query or function), a worker scan at the caret. Transforms: invert if, flip ternary, ternary ↔ if/else, swap operands, De Morgan, merge/split ifs. Pure and unit-tested on synthetic snippets | — |
| P2 | ⌥Enter merges | S–M | Native intentions in the list with the server's; dedupe by id or title; IntelliJ's order; applied at once; the docs page | P1 |
| L1 | TypeScript / JavaScript | M | Queries and syntax table. Function ↔ arrow (N if tsserver's isn't there). Concatenation ↔ template. Add import checked with CJS and ESM under TS 7; preferences passed | P1, P2, A0 |
| L2 | Python | M | Queries and table (`not`, `and`/`or`, `a if c else b`). def ↔ lambda, f-strings. **Add import helper** (§3) first used here | P1, P2, A0 |
| L3 | Go | S–M | Queries for what gopls lacks (invert if if missing, swap operands, split/join `var`) | P1, P2, A0 |
| L4 | C# | S | Only what Roslyn lacks (likely flip conditional, swap operands) | P1, P2, A0 |
| L5 | Kotlin | S–M | After A0: what kotlin-lsp lacks (invert if, De Morgan, string templates) | P1, P2, A0 |
| L6 | Swift | M | Invert if, flip/expand ternary, interpolation, `override` | P1, P2, A0 |
| L7 | C++ | M | Flip ternary, swap operands, De Morgan, braces, split declarations; clangd's tweaks checked | P1, P2, A0 |
| L8 | Rust | S | Check rust-analyzer's assists reach ⌥Enter (resolve, snippets in edits); native only where missing | P2, A0 |
| J1 | Java: intentions through our server | L | `codeAction` and `resolve` in `servers/intellij-lsp`: IntelliJ's intentions and quick fixes at the caret, applied on a copy and diffed to edits. Jar rebuild (as D-500) | — |
| X1 | Surround With / Unwrap | M | Actions (⌥⌘T, ⇧⌘Delete), per-language templates (in the same query files), re-indent, caret placement | P1 |
| X2 | Plugins | S | `[language.intentions]` in `plugin.toml` (query and syntax table), `docs/plugins.md` | P1 |
| P5 | The bulb (optional) | M | The intention bulb at the caret line, throttled checks | P2 |
| — | Postfix completion | — | Separate plan if wanted | — |

**Suggested order:** A0 → P1 → P2 → L1 (TypeScript, Chris's example) → J1 (the biggest single win) → L2 → L3 → L4 → L5 → L6 → L7 → L8 → X1 → X2 → P5.

## Decisions for Chris

1. **Scope of native intentions:** the shapes above (about ten, shared by all languages), or aim at IntelliJ's full per-language catalogues? Recommendation: the shared shapes, plus J1 for Java's full catalogue, then add per-language ones on request.
2. **Preview:** IntelliJ previews an intention's result beside the list. Worth a chunk, since the diff is cheap for native intentions? Recommendation: later, after P2.
3. **Surround With / Unwrap and the bulb:** in scope now, or after the languages? Recommendation: after the languages.
4. **Downloads for checking servers:** as before (TS 7, kotlin-lsp, pyright, IntelliJ into `/tmp`, removed after)? A0 and J1 need them.

## Risks

- **Server titles change between versions,** which makes deduping by title fragile. Prefer kinds and explicit id maps, and fall back to showing both rather than hiding one wrongly.
- **Native transforms know no types.** Inverting `if (x)` in JavaScript as `if (!x)` is always right; other cases aren't. De Morgan and operand swaps must keep the meaning with side effects (`f() && g()` swapped changes evaluation order). Such intentions are offered only where the operands are side-effect free by syntax (names, literals, member access), or are labelled.
- **Java's intentions run IntelliJ code on a copy:** some intentions show dialogs or need an editor. Those are filtered out (headless, no UI), and the list is checked on a sample project.

## Verification, for every chunk

- **Transforms:** unit tests, text in and out, per language and shape, including comments and odd formatting kept, and no change where the intention doesn't apply.
- **Live:** for server-backed chunks, a snapshot against the real server: ⌥Enter at a sample place lists the expected entries, and applying one gives the expected text.
- **Checks:** `cargo fmt --all`, `cargo clippy --workspace --release --all-targets` (no new warnings), `cargo test --workspace`, and `tests/profile_boundary.rs` (no language names in platform crates).
