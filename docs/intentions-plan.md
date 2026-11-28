# Intentions and code-sense conveniences for every major language: work plan (D-503)

**Status:** done (D-505 to D-514), apart from what each decision lists as not done. Approved with Chris's choices (D-503, 2026-11-28): full per-language catalogues, preview now, Surround With / Unwrap / bulb with the platform, downloads into `/tmp`.

Each chunk becomes its own piece of work, with its own decision entry and commit. Tick chunks off in the tables as they land.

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

## What the servers offer (A0, D-504)

**Method:** a script asked each server for code actions at the same eleven kinds of place in a sample file: an `if`, a ternary, a comparison, `&&`, a lambda, string concatenation, a multiple declaration, an unresolved name, a class missing members, a switch, and a selected expression. Real servers, in `/tmp`:
- rust-analyzer (rustup's);
- gopls;
- clangd and sourcekit-lsp (Xcode's);
- Roslyn's server;
- TypeScript 7.0.2's native server;
- pyright;
- kotlin-lsp 271 on a Gradle project.

Our Java server has no code actions yet (J1).

| Place | Rust | TS 7 | Go | Python | C# | Kotlin | Swift | C++ |
|---|---|---|---|---|---|---|---|---|
| `if` | invert if, if → match | — | invert if | — | invert if, to conditional | invert if, if → when, split if, braces | — | — |
| ternary / if-expression | invert if | — | (none in Go) | — | invert conditional, to statements | invert if, braces, if → when | — | swap operands only |
| comparison | flip binary expression | — | — | — | — | flip `<`, `&&` → `\|\|` | De Morgan | swap operands |
| `&&` | De Morgan, flip | — | — | — | `&&` → `\|\|`, split into nested ifs | `&&` → `\|\|`, flip, split if | De Morgan | swap operands |
| lambda / arrow | closure → fn, add braces | — | — | — | block body | to anonymous function, multi-line | — | — |
| concatenation | raw string, extract | — | extract constant | — | interpolated string, raw string | template, `buildString`, raw | interpolation, extract | extract |
| multiple declaration | — | — | — | — | — | (split property) | — | — |
| unresolved name | **import** (`use`), qualify | **import** (ESM: added to the import; CommonJS: `const { x } = require(…)`) | **add import** | — | **add `using`** | **import class** | — | — (include fixer off: OxIDE starts clangd with `--header-insertion=never`, to check) |
| missing members | implement members | implement interface | — (`implementInterface` exists) | — | (not at this place) | (not at this place) | — | define constructor… |
| switch / match | add missing arm | — | fill switch | — | add missing cases, to switch expression | add remaining branches | add missing case | populate switch |
| selection | extract variable / constant / static / function | — | extract variable | — | extract method / local function, introduce local | extract local variable | extract expression / method | extract subexpression |

**What this changes:**
- **TypeScript 7 offers no refactors at all,** only quick fixes (import, implement interface) and source actions. Function ↔ arrow, template strings, invert if and the rest are OxIDE's own for TS 7. Older TypeScript through `typescript-language-server` (projects pinned to ≤6) does have tsserver's refactors, and dedupe keeps those. **Chris's import example works already:** the server picks `import` or `require` by the file's module system (above).
- **pyright offers nothing,** not even add import. Python is the largest native chunk, and the add-import helper (§3) is needed there.
- **Kotlin's kotlin-lsp exposes IntelliJ's Kotlin intentions,** so C3 is gap-filling, not porting. It doesn't resolve actions later (all edits up front), and some entries are halves of a dialog ("Make 'Sq' 'abstract' → Continue / → Cancel"), which should be hidden.
- **rust-analyzer and Roslyn** cover nearly everything. C4 and C6 are mostly about checking these reach ⌥Enter well.
- **gopls** has invert if, add import, fill switch/struct and extract. But it answers **every** place with browser and command actions ("Browse arm64 assembly", "Browse documentation", "Add test", "Split package", "Show compiler optimization details", "Browse gopls feature documentation"), which IntelliJ wouldn't put in ⌥Enter. So **P2 lets a language list action kinds to keep out of the list** (Go: `source.assembly`, `source.doc`, `source.freesymbols`, `source.splitPackage`, `source.toggleCompilerOptDetails`, `source.addTest`, `gopls.doc.features`). They could live in a menu instead.
- **sourcekit-lsp and clangd** have a few (De Morgan, interpolation, swap operands, switch cases, extract). Invert if, ternary and imports are native there.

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
- **The bulb** (P4): IntelliJ shows a bulb at the caret's line when something applies. It needs a cheap "anything here?" check (native: the shape scan; server: a code-action request after typing pauses, throttled).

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
| A0 ✅ (D-504) | What servers offer | S–M | For each server, ask for code actions at a set of sample places (scripted, like the hierarchy checks) and record what comes back. Fill in the `?`s. Find settings or preferences that switch actions on (tsserver preferences, gopls analyses, rust-analyzer assists). No code changes, except preferences that are plainly missing | — |
| P1 ✅ (D-505) | Intentions engine | M | `intentions.scm` captures, shapes, the syntax table, `IntentionContribution` (query or function), a worker scan at the caret. The shared transforms: invert if, flip ternary, ternary ↔ if/else, swap operands, De Morgan, merge/split ifs, braces, split/join declarations. Pure and unit-tested | — |
| P2 ✅ (D-506) | ⌥Enter merges, with preview | M | Native intentions in the list with the server's; dedupe by id or title; IntelliJ's order; applied at once. **Preview** of the selected entry (native: computed; server: resolved for the selected row, debounced). The docs page | P1 |
| P3 ✅ (D-507) | Surround With / Unwrap | M | ⌥⌘T and ⇧⌘Delete, with menus and keymap entries (IntelliJ's). Per-language templates in the same query files. Re-indent and caret placement. Unwrap keeps the body | P1 |
| P4 ✅ (D-508) | The bulb | M | The intention bulb at the caret's line: shown when OxIDE's scan finds something, or a throttled code-action request after typing pauses does; clicking it opens ⌥Enter. Idle stays near 0% CPU | P2 |
| L1 ✅ (D-509) | TypeScript / JavaScript: shared shapes and imports | M | Queries and syntax table. Function ↔ arrow. Concatenation ↔ template. Add import checked with CJS and ESM under TS 7; preferences passed | P1, P2, A0 |
| C1 ✅ partly (D-509) | TypeScript / JavaScript: catalogue | L | WebStorm's list classified; OxIDE's own in batches (e.g. split/merge `if`, `forEach` ↔ `for…of`, optional chaining, destructuring, `async` conversions, JSX attributes) | L1 |
| J1 ✅ (D-514) | Java: IntelliJ's intentions through our server | L | `codeAction` and `resolve` in `servers/intellij-lsp`: IntelliJ's intentions and quick fixes at the caret, applied on a copy and diffed to edits; headless-unsafe ones filtered out. Jar rebuild (as D-500). This *is* Java's catalogue | P2 |
| L2 ✅ (D-510) | Python: shared shapes and imports | M | Queries and table (`not`, `and`/`or`, `a if c else b`). def ↔ lambda, f-strings. The **add-import helper** (§3) | P1, P2, A0 |
| C2 ✅ partly (D-510) | Python: catalogue | L (pyright offers nothing: A0) | PyCharm Community's intentions ported where they're syntax (convert dict literal ↔ `dict()`, flip comparison, quotes, `%` ↔ `format` ↔ f-string, type-annotation intentions…) | L2 |
| C3 ✅ (D-512) | Kotlin: catalogue | S–M | kotlin-lsp exposes IntelliJ's Kotlin intentions (A0): hide dialog halves, check its edits apply (no resolve), fill gaps against IntelliJ Community's list | P1, P2, A0 |
| C4 ✅ (D-512) | Rust: catalogue | M | intellij-rust's list against rust-analyzer's assists; native only where rust-analyzer lacks one | P2, A0 |
| C5 ✅ (D-511) | Go: catalogue | M–L | GoLand's list against gopls; native for the rest (invert if, `if err` helpers, struct tags, receiver conversions…) | P1, P2, A0 |
| C6 ✅ (D-511) | C#: catalogue | M | Rider's list against Roslyn's (most present); native for gaps | P1, P2, A0 |
| C7 ✅ (D-511) | C++: catalogue | L | CLion's list against clangd's tweaks; native for the syntax ones (flip, De Morgan, braces, split declarations, `#include` guards…) | P1, P2, A0 |
| C8 ✅ (D-512) | Swift: catalogue | M | AppCode's list against sourcekit-lsp; native for the rest | P1, P2, A0 |
| X1 ✅ (D-513) | Plugins | S | `[language.intentions]` in `plugin.toml` (query, syntax table, Surround With templates), `docs/plugins.md` | P1, P3 |
| — | Postfix completion | — | Separate plan if wanted | — |

**Order:** A0 → P1 → P2 → P3 → P4 → L1 → C1 (TypeScript, Chris's example) → J1 (Java's whole catalogue) → L2 → C2 → C3 → C4 → C5 → C6 → C7 → C8 → X1.

This is several weeks of work in all. Each chunk ends usable, so it can stop or reorder anywhere.

## Chris's decisions (D-503)

1. **Scope: full catalogues.** Every language aims at IntelliJ's own intention list for it, not only the shared shapes. Each language has a catalogue chunk (C-*) working from a reference list (below): every entry is classified as the server's, IntelliJ's (Java) or OxIDE's own, and OxIDE's are implemented in batches. The shared shapes (P1) are the first batch everywhere.
2. **Preview: now.** The ⌥Enter list shows the selected entry's result beside it, as IntelliJ does: a small diff of the lines it changes.
   - **OxIDE's intentions** compute it directly.
   - **Server actions** are resolved for the selected row only, with a short pause so arrowing through the list doesn't flood the server.
   - **Edits across several files** show the first file and "+N files".
3. **Surround With, Unwrap/Remove and the bulb: with the platform** (P3, P4).
4. **Downloads:** as before, into throwaway `/tmp` folders, deleted afterwards.

### Reference catalogues

What each language's catalogue chunk works from. Porting rules follow CLAUDE.md: IntelliJ Community (Apache-2.0) and intellij-rust (MIT) may be ported with their notices; JetBrains' commercial products' lists are used as **names only** (what to offer), never as code.

| Language | Reference | Roughly |
|---|---|---|
| Java | IntelliJ Community's intentions and quick fixes, run by our server itself (J1) | ~300 |
| Kotlin | IntelliJ Community's Kotlin plugin (`intentionDescriptions`); kotlin-lsp may already expose them (A0) | ~150 |
| Python | IntelliJ Community's Python plugin (PyCharm Community's intentions) | ~50 |
| Rust | intellij-rust's intentions (MIT), against rust-analyzer's assists | ~70, most already in rust-analyzer |
| TypeScript / JavaScript | WebStorm's documented intentions (names only), against tsserver's fixes and refactors | ~100 |
| Go | GoLand's documented intentions (names only), against gopls | ~50 |
| C# | Rider's documented context actions (names only), against Roslyn's | hundreds, most in Roslyn |
| C++ | CLion's documented intentions (names only), against clangd's tweaks | ~50 |
| Swift | AppCode's last documented intentions (names only), against sourcekit-lsp | ~30 |

## Risks

- **Server titles change between versions,** which makes deduping by title fragile. Prefer kinds and explicit id maps, and fall back to showing both rather than hiding one wrongly.
- **Native transforms know no types.** Inverting `if (x)` in JavaScript as `if (!x)` is always right; other cases aren't. De Morgan and operand swaps must keep the meaning with side effects (`f() && g()` swapped changes evaluation order). Such intentions are offered only where the operands are side-effect free by syntax (names, literals, member access), or are labelled.
- **Java's intentions run IntelliJ code on a copy:** some intentions show dialogs or need an editor. Those are filtered out (headless, no UI), and the list is checked on a sample project.

## Verification, for every chunk

- **Transforms:** unit tests, text in and out, per language and shape, including comments and odd formatting kept, and no change where the intention doesn't apply.
- **Live:** for server-backed chunks, a snapshot against the real server: ⌥Enter at a sample place lists the expected entries, and applying one gives the expected text.
- **Checks:** `cargo fmt --all`, `cargo clippy --workspace --release --all-targets` (no new warnings), `cargo test --workspace`, and `tests/profile_boundary.rs` (no language names in platform crates).
