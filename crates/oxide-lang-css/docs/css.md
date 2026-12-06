---
id: lang-css
title: Style sheets
group: Languages
order: 43
summary: CSS, SCSS, LESS, Sass and Stylus: highlighting, folding and structure, completion, hover with MDN's documentation and browser support, checks and formatting from the CSS server, Emmet abbreviations, Introduce and Inline Variable, and Move Ruleset to File.
---
OxIDE edits CSS (`.css`), SCSS (`.scss`), LESS (`.less`), Sass's indented syntax (`.sass`) and Stylus (`.styl`). The first three get everything on this page; Sass and Stylus get highlighting, and Sass a language server of its own (see [Sass and Stylus](#sass-and-stylus)).

| | CSS | SCSS | LESS | Sass | Stylus |
|---|---|---|---|---|---|
| Highlighting | ✓ | ✓ | ✓ | ✓ | ✓ |
| Folding, sticky lines, Structure and breadcrumbs | ✓ | ✓ | ✓ | | |
| Completion, hover, checks | ✓ | ✓ | ✓ | ✓ | |
| Formatting | ✓ | ✓ | ✓ | | |
| Emmet | ✓ | ✓ | ✓ | | |
| Introduce and Inline Variable, Move Ruleset to File | ✓ | ✓ | ✓ | | |

## Editing

- **Highlighting** of selectors (elements, classes, ids, pseudo-classes and attributes), properties, values with their units, colors, strings, at-rules and comments, and in SCSS and LESS their variables, mixins, functions and control directives.
- **Folding:** rules and at-rule blocks (`@media`, `@supports`, `@keyframes`…) fold, as do comments, and in SCSS mixins, functions and control blocks (`@if`, `@each`…). The gutter's arrows fold one; **Code ▸ Folding** folds them all.
- **Sticky lines:** the rule or at-rule the top of the editor is inside stays pinned above the text as you scroll, so you can see which selector a declaration belongs to.
- **Structure and breadcrumbs:** each rule is listed by its selectors, and SCSS's mixins and functions by name, in the Structure tool window and **File Structure** ({{action:ide.fileStructure}}); the breadcrumbs show the rule the caret is in. See [Navigating code](doc:navigation).
- **Comments:** {{action:editor.commentWithLineComment}} comments a line with `/* */` in CSS and with `//` in SCSS, LESS, Sass and Stylus; {{action:editor.commentWithBlockComment}} uses `/* */` everywhere.
- **Quotes** close as you type them.
- **New files:** the Project view's **New ▸ Stylesheet**, **Sass File** and **Stylus File** make a `.css`, `.sass` or `.styl` file.

## Code insight

VS Code's CSS language server serves CSS, SCSS and LESS. OxIDE starts it with `npx` (from the `vscode-langservers-extracted` package) when it isn't installed; installing that package yourself (`npm install -g vscode-langservers-extracted`) makes it start faster.

### Completion

Completion pops up as you type, or with {{action:editor.completeCode}}: properties (with how widely browsers support each), their values and keywords, units, at-rules, pseudo-classes and pseudo-elements, colors and functions, and in SCSS and LESS your variables and mixins. Choosing a property adds its `:` and opens the values' list; choosing a value adds the `;`.

![Completion in a style sheet: a property's values, with what each one does and how widely browsers support it](screenshot:css-completion)

### Documentation

Hovering over a property, a value or an at-rule shows MDN's description of it, the browsers that support it and the syntax it takes. {{action:editor.quickDocumentation}} shows the same at the caret. {{action:editor.externalDocumentation}} opens its page on MDN in your browser.

### Checks

The server checks the sheet as you type and marks problems in the editor, the scroll bar and the [Problems tool window](doc:problems):

- syntax errors: a missing brace, colon or semicolon, an unfinished at-rule;
- unknown properties and at-rules;
- a vendor-prefixed property (`-webkit-…`) without its standard property beside it;
- empty rules;
- properties that the element's `display` makes do nothing (`width` on an inline element, `float` on a flex item);
- an `@font-face` without its `src` or `font-family`;
- hex colors of the wrong length, and the wrong number of arguments to a color function (`rgb()`, `hsl()`).

**Settings ▸ Languages & Frameworks ▸ Style Sheets ▸ Validate style sheets** turns the checks off.

### Navigating and renaming

{{action:editor.gotoDeclaration}} on a variable (a custom property, an SCSS `$variable` or a LESS `@variable`) goes to its declaration, {{action:editor.findUsages}} lists where it's used, and **Refactor ▸ Rename** ({{action:refactoring.rename}}) renames it everywhere in the sheet. The name at the caret is highlighted wherever it's used.

### Formatting

**Code ▸ Reformat Code** ({{action:editor.reformatCode}}) lays the sheet out with the server's formatter, indenting by the file's indent. To reformat on save, turn on **Reformat code** in **Settings ▸ Tools ▸ Actions on Save**.

## Emmet

In CSS, SCSS and LESS, a property's abbreviation followed by Tab at the start of a declaration expands to the whole declaration, as Emmet does in IntelliJ:

| Type | Get |
|---|---|
| `m10` | `margin: 10px;` |
| `p10-20` | `padding: 10px 20px;` |
| `w50p` | `width: 50%;` |
| `fz1.5e`, `lh1.4r` | `font-size: 1.5em;`, `line-height: 1.4rem;` |
| `d:f`, `df` | `display: flex;` |
| `c#3` | `color: #333;` |
| `pos:a!` | `position: absolute !important;` |
| `bgc` | `background-color: ;`, with the caret where the value goes |

Numbers take `px` unless they say otherwise (`p` for percent, `e` for em, `r` for rem, `x` for ex). A property without a value leaves the caret in the value, ready to type.

## Refactoring

With the caret in a declaration's value, {{action:editor.showIntentionActions}} offers **Introduce variable**: the value (or the part of it you selected) becomes a variable named after the property, and the declaration uses it. In CSS it's a custom property in `:root` (made at the top if there's none) used as `var(--color)`; in SCSS a `$color` and in LESS an `@color`, declared at the top after the imports. A name that's taken gets a number (`--color-2`).

![Show Context Actions on a border's value, offering Introduce variable, with a preview of the custom property it adds to :root](screenshot:css-introduce-variable)

On a variable's use, **Inline variable** puts its value in each place it's used and removes its declaration.

**Move Ruleset to File…** (Refactor, or the editor's right-click menu under Refactor) moves the rule the caret is in, whole, to the end of another style sheet (made if it isn't there).

## Sass and Stylus

Sass's indented syntax and Stylus are highlighted: comments, strings, numbers with their units and colors, variables (`$name`, and Stylus's `name =`), at-rules, Sass's `=mixin` and `+include`, selectors, properties and functions, in the same colors as CSS.

`.sass` files also get Some Sass's language server (`some-sass-language-server`, started with `npx` when it isn't installed): completion, hover, going to declarations and usages, and checks. Folding, sticky lines and the Structure window aren't available for Sass or Stylus, and Stylus has no language server.

## Style sheets in other files

The CSS in an HTML file's `<style>` elements is highlighted as CSS and completed by the HTML server: see [HTML](doc:lang-html). A Svelte, Vue or Astro component's `<style>` block is highlighted in its own language (CSS, or SCSS or LESS when its `lang` says so).

## Settings

**Settings ▸ Languages & Frameworks ▸ Style Sheets**:

| Setting | What it does |
|---|---|
| **Validate style sheets** | The server's syntax errors and warnings in CSS, SCSS and LESS. On by default. |

The editor's own settings (indents, folding, sticky lines) are in **Settings ▸ Editor**; a style sheet's indent can also come from the project's `.editorconfig`.
