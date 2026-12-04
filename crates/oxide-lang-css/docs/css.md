---
id: lang-css
title: Style sheets
group: Languages
order: 43
summary: CSS, SCSS, LESS, Sass and Stylus: highlighting, completion, checks and formatting from the CSS server, MDN's documentation, Introduce and Inline Variable, Move Ruleset to File.
---
OxIDE edits CSS (`.css`), SCSS (`.scss`), LESS (`.less`), Sass's indented syntax (`.sass`) and Stylus (`.styl`).

## CSS, SCSS and LESS

CSS, SCSS and LESS are highlighted and folded, and VS Code's CSS server (started with `npx` when it isn't installed) completes properties and values, checks the sheet and formats it. Hovering over a property shows MDN's description of it with how widely browsers support it; {{action:editor.externalDocumentation}} opens its MDN page.

## Refactoring

With the caret in a declaration's value, {{action:editor.showIntentionActions}} offers **Introduce variable**: the value (or the part of it you selected) becomes a variable named after the property, and the declaration uses it. In CSS it's a custom property in `:root` (made at the top if there's none) used as `var(--color)`; in SCSS a `$color` and in LESS an `@color`, declared at the top after the imports. A name that's taken gets a number (`--color-2`).

On a variable's use, **Inline variable** puts its value in each place it's used and removes its declaration.

**Move Ruleset to File…** (Refactor, or the editor's right-click menu under Refactor) moves the rule the caret is in, whole, to the end of another style sheet (made if it isn't there).

## Sass and Stylus

Sass's indented syntax and Stylus are highlighted: comments, strings, numbers and colours, variables, at-rules, Sass's `=mixin` and `+include`, selectors, properties and functions. `.sass` files also get Some Sass's language server (started with `npx` when it isn't installed): completion, hover, navigation and checks. Folding and the Structure window aren't available for them. New ▸ **Sass File** and **Stylus File** make them.
