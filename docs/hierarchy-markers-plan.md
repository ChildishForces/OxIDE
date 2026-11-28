# Hierarchy markers for every major language: work plan (D-490)

## Context

Rust now has IntelliJ's hierarchy markers (D-482, D-483, D-489):
- **I↑ / O↑** on a member that implements or overrides something;
- **I↓ / O↓** on an interface, a type or a member that has implementations;
- tooltips, click to jump or choose, and **Go to Super Method** (⌘U).

Chris wants the same for all the major languages. This plan breaks that into chunks that can each be committed and verified on their own.

**Status:** done, apart from X2 (deferred, D-502) and Groovy (no server). Planned and approved by Chris (D-490, 2026-11-28). Each chunk below becomes its own piece of work, with its own decision entry and commit. Tick chunks off in the table as they land.

## Where we start

- **Platform** (`crates/oxide-workbench/src/hierarchy.rs`, `language.rs`):
  - A language contributes `HierarchyContribution { extensions, find, has_default }`.
  - `find(text) -> Vec<HierarchyItem>` is hand-written Rust per language (`oxide-lang-rust/src/hierarchy.rs`, a tree-sitter walk).
  - Kinds: `Interface`, `Type`, `Member { provided }`, `Implementing`.
  - ↓ markers ask `textDocument/implementation`; ↑ markers ask `textDocument/declaration`.
  - Asks go to every item in the file shown, after a 600 ms pause, once the server is quiescent.
- **Rust-specific assumptions that won't carry over:**
  1. **↑ through `textDocument/declaration`.** Only rust-analyzer maps an impl member to its trait's member this way. The other servers don't, or they treat declaration as definition.
  2. **↑ is known from syntax alone.** Every member of `impl Trait for X` implements something. In Java (`@Override` is optional), TypeScript, Python, Go and C#/Swift interface conformance, a method may or may not override anything: it's a candidate until resolved.
  3. **One request per item, for the whole file.** That's fine for Rust files, but in a big Java or TypeScript class every method is a candidate.
- **Servers** (from the survey; marked ✔ known, ? to check first in that chunk):

| Language (crate) | Server | `implementation` | Super / base | Notes |
|---|---|---|---|---|
| TypeScript / JavaScript (`typescript`) | typescript-language-server; TS 7 native | ✔ (TS 7: ?) | ✘ | `override` is optional; `implements` is checked by structure |
| Java (`java`) | our `servers/intellij-lsp` | ✘ not implemented | ✘ | We own the server: IntelliJ has exact APIs for both. Jar rebuild + hash |
| Kotlin (`kotlin`) | JetBrains `kotlin-lsp` | ? | ? | The `override` keyword is required |
| C# (`csharp`) | Roslyn | ✔ | ✘ (Go to Base isn't LSP) | `override` required; interface members are implicit |
| Swift (`swift`) | sourcekit-lsp | ✔ ? | typeHierarchy ? | `override` required for classes; protocol conformance is implicit |
| Go (`go`) | gopls | ✔ in both directions | the same request | Interfaces are implicit: no syntax says what implements what |
| C++ (`c`) | clangd | ✔ (virtuals, derived classes) | typeHierarchy ✔ | `override` is optional |
| Python (`python`) | pyright | ✘ | ✘ (declaration = definition) | No `override` keyword (`@override` is optional) |
| Groovy (`groovy`) | none | — | — | Nothing to ask |
| Vue / Svelte / Astro (`web`) | their servers (proxying TS) | ? | ✘ | Script blocks are injected TS/JS |

Out of scope, since they have no hierarchy worth marking: C (no classes), Lua, Proto, GraphQL. GraphQL's `implements` could be added later.

## Design: generalize once, then each language is mostly data

### 1. Query-driven finders (replacing hand-written walkers)

A language supplies `queries/hierarchy.scm`, a tree-sitter query with fixed capture names, and the platform turns it into the `find` function. It's the same idea as `highlights.scm`, and it means plugins get the feature through their manifest. Captures (final names settled in chunk P1):
- `@interface` / `@type` with `@name`: declarations that can have implementations.
- `@supers` with `@super.name`: the supertypes as written (`extends A implements B`, `: Base`, `class C(Base)`, `impl Trait for`).
- `@member` with `@name`, plus `@member.provided` (it has a default or body, so an implementation overrides it) and `@member.abstract`.
- `@member.overriding`: it certainly implements or overrides something (Rust's impl items, an `override` keyword). Other members of a type that has supertypes are **candidates**.

The engine (in `oxide-workbench`, reusing `oxide_syntax`'s query and grammar loading) nests members under their type by node range and returns `HierarchyItem`s. These gain: a `certain` flag for implementing items, each type's supertype names and positions, and each member's owner. Rust's finder is ported onto it, and its existing tests must pass unchanged.

### 2. Strategies to find the "up" end, chosen per language (`HierarchyContribution::up`)

- **`Declaration`:** today's, for rust-analyzer.
- **`SupersByName`** (the default): ask `textDocument/definition` on each supertype's name as written. Then run the language's finder on that file (open editor's text first, else disk, on a worker, as `classify` does now) and look for a member of the same name, going up to 3 levels. The result also decides I↑ vs O↑. It needs only `definition`, which every server here has.
- **`Implementation`** (Go): gopls answers `implementation` both ways. A concrete method gives the interface methods it satisfies, so those are its ↑.

### 3. Strategies to find the "down" end (`HierarchyContribution::down`)

- **`Implementation`** (the default): today's, used only if the server `supports("implementationProvider")` (`LspClient::supports`, already there).
- **`References`** (for servers without `implementation`, e.g. pyright): `textDocument/references` on the name, keeping only places that are a supertype name in a type's `@supers`, or, for a member, a same-named member of such a type. Each kept place is checked with the finder on its file.

### 4. Budget: ask about what's on screen

Today's approach asks about every item in the file at once, which doesn't scale to big classes. Instead, borrow the code-vision approach (D-481, `code_vision.rs`):
- ask only within about 40 lines of the view;
- keep at most four requests in flight;
- cancel requests that scroll away;
- cache answers by item identity across edits (as now).

**Measure:** a 3,000-line TypeScript or Java file, scrolled top to bottom with `OXIDE_TRACE_STALLS=1`, then the requests and the server's CPU.

### 5. Go to Super Method and the docs

- ⌘U uses the language's up strategy.
- The user page (`navigation.md`) gets a per-language table of what's marked.
- `workbench.md` and `plugins.md` are updated.

## Chunks

Each language chunk delivers, unless the table says otherwise:
- its `hierarchy.scm`, with unit tests on snippets covering each kind;
- its `up`/`down` choice;
- a small fixture project (`fixtures/hierarchy-<lang>/`) and a snapshot against the real server:
  - markers on an interface, an abstract or virtual member, an implementation and an override;
  - a click that lists several targets;
  - ⌘U from inside a method body;
- a decision entry.

Sizes: **S** ≈ under half a day, **M** ≈ a day, **L** ≈ several days.

| # | Chunk | Size | Contents | Depends on |
|---|---|---|---|---|
| P1 ✅ (D-491) | Query-driven finder | M | Capture convention, engine, `HierarchyItem` gains `certain`, supertypes and owner. Rust ported to `queries/hierarchy.scm` with the same tests. No visible change | — |
| P2 ✅ (D-491) | Up/down strategies | M | `SupersByName` (definition → finder on the target → member by name, 3 levels, cached by location), `Implementation` used both ways, `References` filtering, candidates shown only once resolved. Capability checks. Rust stays on `Declaration` | P1 |
| P3 ✅ (D-491) | Asking about what's on screen | S–M | Window around the view, 4 in flight, cancelling, a timed redraw (no polling). Measured before and after on a big file | P1 |
| L1 ✅ (D-492) | TypeScript / JavaScript / TSX | M | Classes, abstract classes, interfaces, `extends`/`implements`, object-literal-free. `SupersByName` + `Implementation`. Check the TS 7 native server too. JS: classes only | P1–P3 |
| L2 ✅ (D-494) | C# | M | `override` certain. Interface members implicit (candidates). Abstract, virtual, interfaces down through Roslyn `implementation` | P1–P3 |
| L3 ✅ (D-495) | Kotlin | M | `override` certain; `open`/`abstract`/interface down. **First check** kotlin-lsp's `implementation`; if missing, use `References` | P1–P3 |
| L4 ✅ (D-496) | Swift | M | Classes (`override`), protocols (implicit conformance), extensions adding conformance. Check sourcekit-lsp's `implementation` on protocol requirements | P1–P3 |
| L5 ✅ (D-497) | Go | M | Interfaces and their methods down; concrete methods up, both via gopls `implementation`. Every method is a candidate, so P3's budget matters most here | P1–P3 |
| L6 ✅ (D-498) | C++ | M | `virtual`/`override`/`= 0` (pure means abstract), base-specifier lists; clangd `implementation` down. Headers vs sources: the declaration in a class body is the marked line | P1–P3 |
| L7 ✅ (D-499) | Python | M | Classes with bases (not `object`), `@abstractmethod`, `Protocol`, `@override`. Up by `SupersByName`; down by `References` (pyright has no `implementation`) | P1–P3 |
| L8 ✅ (D-500) | Java: server side | L | In `servers/intellij-lsp`: `textDocument/implementation` (`DefinitionsScopedSearch`: class inheritors, overriding methods) and `textDocument/declaration` → super methods (`PsiMethod.findSuperMethods`). Rebuild the jar, update the hash (`build.sh`, IC-263.7307.353, kotlinc 2.4, JDK 25) | P1 |
| L9 ✅ (D-500) | Java: markers | S–M | `@Override` certain, interfaces, abstract classes and methods, `extends`/`implements`. `up: Declaration` (exact, as Rust's), `down: Implementation` | L8, P1–P3 |
| X1 ✅ (D-501) | Plugins | S | `hierarchy = "queries/hierarchy.scm"` and `up`/`down` keys in `plugin.toml` (`oxide-plugins/src/manifest.rs`), `PluginLanguage` passing them through, `docs/plugins.md`, the `lang-zig` example if Zig has something to mark | P1, P2 |
| X2 ⏸ deferred (D-502) | Vue / Svelte / Astro | M–L, optional | Markers in script blocks: run the injected TS/JS finder over injection layers, map positions back. Check what each server answers first | L1 |
| P4 ✅ (D-493) | Two icons on a line | S | A member that both overrides and is overridden (`Dog.speak`) shows only its ↑ today; IntelliJ shows both. Room for two icons in the gutter's column, and which one a click on each means (found in L1) | P1 |
| — | Groovy | — | Deferred until it has a language server (could be done within a file from syntax alone, but that's not this feature) | — |

**Suggested order:** P1 → P2 → P3 → L1 (most used, and tests the most new machinery) → L2 → L3 → L4 → L5 → L6 → L7 → L8 → L9 → X1 → X2. L8 can run in parallel with anything after P1.

## Risks and open questions (to settle at the start of the chunk they affect)

- **Server answers vary.** Each language chunk starts by asking its server by hand, on its fixture, what `implementation`, `definition` and `references` return. Then it picks the strategy, and records it in the chunk's decision.
- **Cost on servers that are slow to answer `implementation`** (Roslyn, kotlin-lsp, tsserver on big projects). P3's budget and caching cover it, and each chunk measures it on a big file.
- **`SupersByName` is approximate where names resolve through generics, aliases or re-exports.** Definition handles most of these. Where it fails, the marker stays I↑ (certain) or isn't shown (candidate), never wrong.
- **Python without `implementation`:** `References` costs more (a project-wide search per item), so on screen only. If too slow, offer ↑ only.
- **Java needs the IntelliJ toolchain** to rebuild the jar: platform IC-263.7307.353, kotlinc 2.4+, JDK 25+.

## Verification, for every chunk

- `cargo fmt --all`, `cargo clippy --workspace --release --all-targets` (no new warnings), `cargo test --workspace`.
- Finder unit tests per language, including a no-errors parse of the fixture, and the identities surviving edits.
- A snapshot against the real server on the chunk's fixture (`OXIDE_SNAPSHOT_WAIT`, `OXIDE_SNAPSHOT_INPUT` clicks and ⌘U), read and described in the decision entry.
- P3 and each big-language chunk: `OXIDE_TRACE_STALLS=1` on a 3,000-line file, with no new stalls. Request counts before and after.
- `tests/profile_boundary.rs` passes: no language or tool named in platform crates.
