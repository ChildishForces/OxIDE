; Vue: scripts and `{{ }}`/directive expressions as TypeScript (a superset
; of JavaScript), styles as SCSS (a superset of CSS); after
; tree-sitter-vue's `queries/vue/injections.scm` (MIT), modified: not read
; from `lang` (one pattern per element, so no overlapping layers).

(script_element
  (raw_text) @injection.content
  (#set! injection.language "typescript"))

(style_element
  (raw_text) @injection.content
  (#set! injection.language "scss"))

(interpolation
  (raw_text) @injection.content
  (#set! injection.language "typescript"))

(directive_attribute
  (quoted_attribute_value
    (attribute_value) @injection.content)
  (#set! injection.language "typescript"))
