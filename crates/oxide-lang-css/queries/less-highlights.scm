; LESS: its own patterns, after tree-sitter-less's `queries/highlights.scm`
; (MIT, LICENSE-tree-sitter-less), modified: OxIDE's capture names and
; first-match order; `@variables` as constants (as SCSS's `$variables`).
; CSS's query (css-highlights.scm) follows this, as LESS extends CSS.

(js_comment) @comment

[
  "@import"
  "@namespace"
  "@charset"
] @keyword

(arguments
  (variable) @variable.parameter)

(variable) @constant

(function_name) @function

(keyword_query) @function

(import_statement
  (identifier) @function)
