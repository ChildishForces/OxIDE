; go.mod, after tree-sitter-go-mod's `queries/highlights.scm` (MIT,
; LICENSE-tree-sitter-go-mod), modified: module paths as modules,
; versions as numbers (GoLand's), `=>` plain.

(comment) @comment

[
  "require"
  "replace"
  "go"
  "toolchain"
  "exclude"
  "retract"
  "module"
  "tool"
  "ignore"
] @keyword

(module_path) @module

[
  (version)
  (go_version)
  (toolchain_name)
] @number

[
  (interpreted_string_literal)
  (raw_string_literal)
  (file_path)
] @string
