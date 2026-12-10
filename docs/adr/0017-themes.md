# ADR 0017: Themes in TOML, OxIDE's own keys, switched live

- **Status:** accepted (maintainer, 2026-11-25): TOML rather than JSON; OxIDE's own key names; live switching; UI and editor colours in one file; Dark and Light built in. Each but TOML was the recommended option; TOML was the maintainer's own ask. Logged as D-339.
- **Supersedes:** PLAN §2.7's "import `.theme.json` from the JB New UI and Darcula" as the theme format. Importing IntelliJ themes stays possible as a converter into this format.
- **Builds on:** D-119, D-188 (density as a runtime switch), D-276 (focus borders), D-077/D-079 (syntax colours by capture name), D-112 (IntelliJ's New UI icons).

## Context

Until now every colour was a constant: 27 in `oxide_ui::theme`, a capture-name table in `syntax_theme`, and about 300 `Color::hex` literals across 60 files. There was one look (IntelliJ Islands Dark with Darcula's editor), and the gear menu's Theme ▸ listed only "Dark".

## Decision

1. **Format: TOML.** One file per theme: `name`, `dark`, optional `extends`, a `[palette]` of named colours, tables of colour keys (`[ui]`, `[editor]`, `[button]`, `[vcs]`, `[diff]`, `[terminal]`, …), a `[syntax]` table by tree-sitter capture name (colour or `{ color, bold, italic, underline, strikethrough }`), and `[icons]` colour swaps. A value is `#rrggbb`, `#rrggbbaa`, `rgba(…)`, a palette name, another key (`"ui.background"`, `"syntax.keyword"`) or `{ color, alpha }`.
2. **Keys are OxIDE's own** (`ui.text`, `editor.caret`, `diff.added`): about 230, each a `theme::Token`. They name what OxIDE draws, not IntelliJ's thousands of Swing keys. An IntelliJ importer, if wanted, translates into them.
3. **One file holds UI and editor colours.** No separate colour scheme. A theme that only wants new syntax colours `extends` another and sets `[syntax]`.
4. **Live switching.** Choosing a theme repaints every window at once, with no restart. Widgets read colours as they draw. A widget that keeps a colour keeps a `theme::Paint` (a token, a faded token or a fixed colour). `Paint` has no `From<Color>`, so a themed colour can't be frozen by accident. Caches of text shaped in theme colours drop on `Widget::theme_changed`.
5. **Built in: Dark and Light.** Dark is today's look, pixel for pixel. Light is IntelliJ's Islands Light with its Light editor scheme. User themes live in `themes/` beside `settings.toml`, are read again when that folder changes, and may extend a built-in or each other.

## Consequences

- UI code doesn't write colour literals any more: it names a token, or adds one (a key in `tokens.rs`, a value in both built-in files; a test fails if a built-in misses a key).
- The bundled icons are IntelliJ's dark set; a light theme swaps their colours with `[icons]` (IntelliJ's dark → light palette where known), re-rasterizing on the next draw.
- A theme switch costs one full repaint of each window plus re-asking language servers for semantic tokens. Nothing changes between switches: a colour lookup is an atomic load and an index.
- Metrics (sizes, radii) and fonts stay in code for now. Themes could carry them later, as IntelliJ's do.
