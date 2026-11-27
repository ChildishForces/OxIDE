; Vue single-file components, after tree-sitter-vue's
; `queries/vue/highlights.scm` (MIT, LICENSE-tree-sitter-vue), modified:
; its Neovim `inherits: html_tags` written out (markup.scm follows this),
; OxIDE's capture names and first-match order; `{{ }}` and directive values
; are TypeScript (injections). Directives (`v-if`, `:prop`, `@click`) as
; keywords and their arguments as properties, as WebStorm shows them.

; A directive's value is TypeScript (injections), not a string: no colour
; of its own, so TypeScript's show on plain text.
(directive_attribute
  (quoted_attribute_value
    (attribute_value) @none))

(directive_name) @keyword

(directive_modifier) @keyword

(dynamic_directive_inner_value) @property

(directive_value) @property

(directive_attribute
  [
    ":"
    "@"
    "#"
    "."
  ] @keyword)

(entity) @string.escape
