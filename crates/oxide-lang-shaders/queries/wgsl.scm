; WGSL: OxIDE's own (tree-sitter-wgsl-bevy ships no queries), for its node
; names (MIT, LICENSE-tree-sitter-wgsl-bevy). RustRover's WGSL colours:
; keywords, built-in and declared types in the type colour, functions,
; attributes (`@vertex`, `@group(0)`) as annotations, struct members purple.
; Bevy's `#import`/`#ifdef` (naga_oil) as keywords. The keyword list is the
; grammar's own tokens (an older WGSL: `type` aliases, no `const`).

[
  (line_comment)
  (block_comment)
] @comment

(attribute
  "@" @annotation
  (identifier) @annotation)

(function_declaration
  name: (identifier) @function)

(struct_declaration
  name: (identifier) @type)

(struct_member
  (variable_identifier_declaration
    name: (identifier) @property))

; Built-in types are the grammar's own tokens.
[
  "array"
  "bool"
  "f16"
  "f32"
  "i32"
  "mat2x2"
  "mat2x3"
  "mat2x4"
  "mat3x2"
  "mat3x3"
  "mat3x4"
  "mat4x2"
  "mat4x3"
  "mat4x4"
  "ptr"
  "sampler"
  "sampler_comparison"
  "texture_1d"
  "texture_2d"
  "texture_2d_array"
  "texture_3d"
  "texture_cube"
  "texture_cube_array"
  "texture_depth_2d"
  "texture_depth_2d_array"
  "texture_depth_cube"
  "texture_depth_cube_array"
  "texture_depth_multisampled_2d"
  "texture_multisampled_2d"
  "texture_storage_1d"
  "texture_storage_2d"
  "texture_storage_2d_array"
  "texture_storage_3d"
  "u32"
  "vec2"
  "vec3"
  "vec4"
] @type

; Built-in types, then constructors of declared ones (capitalised), then
; calls, then any other type.
((type_declaration
  (identifier) @type)
  (#match? @type "^(bool|f16|f32|i32|u32|vec[234][fiuh]?|mat[234]x[234][fh]?|array|atomic|ptr|sampler|sampler_comparison|texture_[a-z_0-9]+)$"))
((type_constructor_or_function_call_expression
  (type_declaration
    (identifier) @type))
  (#match? @type "^[A-Z]"))
(type_constructor_or_function_call_expression
  (type_declaration
    (identifier) @function))
(type_declaration
  (identifier) @type)

(type_alias_declaration
  (identifier) @type)

[
  (address_space)
  (access_mode)
  (texel_format)
] @keyword

(bool_literal) @keyword

[
  (int_literal)
  (float_literal)
] @number

((identifier) @constant
  (#match? @constant "^[A-Z][A-Z0-9_]+$"))

(import_path
  (identifier) @module)

[
  "bitcast"
  "break"
  "case"
  "continue"
  "continuing"
  "default"
  "discard"
  "else"
  "enable"
  "fallthrough"
  "fn"
  "for"
  "if"
  "let"
  "loop"
  "override"
  "return"
  "struct"
  "switch"
  "var"
  "while"
  "as"
  "type"
  "function"
  "private"
  "storage"
  "uniform"
  "workgroup"
  "read"
  "write"
  "read_write"
  (preproc_import)
  (define_import_path)
] @keyword
