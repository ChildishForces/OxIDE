; WIT highlighting, after the Bytecode Alliance's tree-sitter-wit
; `queries/highlights.scm` (Apache-2.0 WITH LLVM-exception,
; LICENSE-tree-sitter-wit), modified: reordered for OxIDE's first-match
; rule (upstream is written for Neovim's last-match one), its captures
; mapped to OxIDE's names, punctuation left plain.

; Doc comments (`///`, `/** */`) before plain ones.
(line_comment
  (doc_comment)) @comment.documentation
(block_comment
  (doc_comment)) @comment.documentation
[
  (line_comment)
  (block_comment)
] @comment

; Feature gates: `@since(version = 1.0.0)`, `@unstable(feature = x)`.
(_
  .
  "@" @attribute
  .
  [
    "since"
    "unstable"
    "deprecated"
  ] @attribute)
(unstable_gate
  feature: (id) @string)
(external_id
  "@" @attribute
  "external-id" @attribute
  id: (string_literal) @string)

; Declared names.
(world_item
  name: (id) @type)
(interface_item
  name: (id) @type)
(record_item
  name: (id) @type)
(variant_items
  name: (id) @type)
(enum_items
  name: (id) @type)
(flags_items
  name: (id) @type)
(resource_item
  name: (id) @type)
(type_item
  alias: (id) @type)
(func_item
  name: (id) @function)
(resource_method
  name: (id) @function)
(import_item
  name: (id) @function
  (extern_type
    (func_type)))
(export_item
  name: (id) @function
  (extern_type
    (func_type)))
(import_item
  name: (id) @type)
(export_item
  name: (id) @type)

; Fields and cases.
(record_field
  name: (id) @property)
(flags_field) @constant
(variant_case
  name: (id) @constant)
(enum_case) @constant

; Package names and versions.
(decl_head
  (id) @module)
(use_path
  (id) @module)
(version) @number
(uint) @number

; Types in signatures.
(ty
  (id) @type)
(handle
  (id) @type)

[
  "u8"
  "u16"
  "u32"
  "u64"
  "s8"
  "s16"
  "s32"
  "s64"
  "f32"
  "f64"
  "char"
  "bool"
  "string"
] @type.builtin

[
  "type"
  "interface"
  "world"
  "package"
  "resource"
  "record"
  "enum"
  "flags"
  "variant"
  "func"
  "static"
  "async"
  "constructor"
  "include"
  "import"
  "export"
  "use"
  "as"
  "with"
  "tuple"
  "list"
  "option"
  "result"
  "map"
  "borrow"
  "future"
  "stream"
] @keyword
