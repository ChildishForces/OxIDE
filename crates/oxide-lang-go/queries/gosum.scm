; go.sum, after tree-sitter-go-sum's `queries/highlights.scm` (MIT,
; LICENSE-tree-sitter-go-sum), modified: module paths as modules,
; versions as numbers, hashes plain (hash versions, `h1:`, as keywords).

(module_path) @module

(module_version) @number

(hash_version) @keyword

(checksum
  "go.mod" @string)
