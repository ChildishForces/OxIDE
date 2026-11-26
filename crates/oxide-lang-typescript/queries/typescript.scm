; TypeScript, before JavaScript's (in .ts and .tsx files).
; Adapted from tree-sitter-typescript 0.23.2's highlights.scm (MIT; see
; LICENSE-tree-sitter-typescript). Modified: declarations' names, type
; parameters, decorators and accessibility; kept before JavaScript's
; patterns (OxIDE: the first pattern capturing a node wins).

; Types

(interface_declaration
  name: (type_identifier) @type)
(type_alias_declaration
  name: (type_identifier) @type)
(enum_declaration
  name: (identifier) @type)
(abstract_class_declaration
  name: (type_identifier) @type)
(type_parameter
  name: (type_identifier) @type.parameter)

(type_identifier) @type
(predefined_type) @type.builtin

(type_arguments
  "<" @punctuation.bracket
  ">" @punctuation.bracket)

(decorator "@" @attribute
  [
    (identifier) @attribute
    (call_expression function: (identifier) @attribute)
  ])

; Signatures

(method_signature
  name: (property_identifier) @function.method)
(abstract_method_signature
  name: (property_identifier) @function.method)
(function_signature
  name: (identifier) @function)

; Parameters

(required_parameter
  pattern: (identifier) @variable.parameter)
(optional_parameter
  pattern: (identifier) @variable.parameter)

; Keywords

[
  "abstract"
  "declare"
  "enum"
  "export"
  "implements"
  "interface"
  "keyof"
  "namespace"
  "private"
  "protected"
  "public"
  "type"
  "readonly"
  "override"
  "satisfies"
  "infer"
  "is"
  "asserts"
  "module"
  "global"
] @keyword

(accessibility_modifier) @keyword
