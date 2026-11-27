; Java properties and .env files, after tree-sitter-properties'
; `queries/highlights.scm` (MIT, LICENSE-tree-sitter-properties),
; modified: OxIDE's first-match order (specific before generic), its
; capture names, separators plain.

(comment) @comment

((substitution
  (key) @constant)
  (#match? @constant "^[A-Z0-9_]+"))

[
  "${"
  "}"
] @punctuation.special

(key) @property

(value
  (escape) @string.escape)

(value) @string

((index) @number
  (#match? @number "^[0-9]+$"))
