; go.work, after tree-sitter-go-work's `queries/highlights.scm` (MIT,
; LICENSE-tree-sitter-go-work), modified as go.mod's.

(comment) @comment

[
  "replace"
  "go"
  "use"
] @keyword

(module_path) @module

[
  (version)
  (go_version)
] @number

[
  (interpreted_string_literal)
  (raw_string_literal)
  (file_path)
] @string
