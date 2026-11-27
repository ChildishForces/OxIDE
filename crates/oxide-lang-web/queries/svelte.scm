; Svelte components, after tree-sitter-svelte's `queries/highlights.scm`
; (MIT, LICENSE-tree-sitter-svelte), modified: its Neovim `inherits: html`
; written out (markup.scm follows this), OxIDE's capture names; block tags'
; marks (`#`, `:`, `/`, `@`) with their keywords; expressions are
; TypeScript (injections).

[
  "as"
  "key"
  "html"
  "snippet"
  "render"
  "const"
  "if"
  "else"
  "then"
  "each"
  "await"
  "catch"
  "debug"
  "#"
  ":"
  "/"
  "@"
] @keyword

(snippet_name) @function

[
  "{"
  "}"
] @punctuation.special

(entity) @string.escape
