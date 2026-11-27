; GLSL, after tree-sitter-glsl's `queries/highlights.scm` (MIT,
; LICENSE-tree-sitter-glsl), modified: OxIDE's capture names and
; first-match order; `gl_` built-ins as built-in variables (the keyword
; colour). C's query (oxide-lang-c) follows this, as upstream's
; `inherits: c`.

((identifier) @variable.builtin
  (#match? @variable.builtin "^gl_"))

[
  "in"
  "out"
  "inout"
  "uniform"
  "shared"
  "layout"
  "attribute"
  "varying"
  "buffer"
  "coherent"
  "readonly"
  "writeonly"
  "precision"
  "highp"
  "mediump"
  "lowp"
  "centroid"
  "sample"
  "patch"
  "smooth"
  "flat"
  "noperspective"
  "invariant"
  "precise"
  "subroutine"
  (extension_storage_class)
] @keyword
