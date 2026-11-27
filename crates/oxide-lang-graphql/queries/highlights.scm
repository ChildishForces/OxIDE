; GraphQL: OxIDE's own (tree-sitter-graphql 0.3 ships no queries), after
; nvim-treesitter's for the same grammar's node names. IntelliJ's colours:
; keywords, type names in the type colour, fields purple, arguments and
; variables as parameters, directives as annotations.

(comment) @comment

(description
  (string_value) @comment.documentation)

; Definitions and their names
(object_type_definition
  (name) @type)
(interface_type_definition
  (name) @type)
(union_type_definition
  (name) @type)
(enum_type_definition
  (name) @type)
(scalar_type_definition
  (name) @type)
(input_object_type_definition
  (name) @type)
(object_type_extension
  (name) @type)
(interface_type_extension
  (name) @type)
(enum_type_extension
  (name) @type)
(union_type_extension
  (name) @type)
(input_object_type_extension
  (name) @type)
(scalar_type_extension
  (name) @type)
(named_type
  (name) @type)

(directive_definition
  "@" @annotation
  (name) @annotation)
(directive
  "@" @annotation
  (name) @annotation)

(operation_definition
  (name) @function)
(fragment_definition
  (fragment_name) @function)
(fragment_spread
  (fragment_name) @function)

(field_definition
  (name) @property)
(input_value_definition
  (name) @variable.parameter)
(argument
  (name) @variable.parameter)
(object_field
  (name) @property)
(alias
  (name) @property)
(field
  (name) @property)

(enum_value_definition
  (enum_value) @constant)
(enum_value) @constant

(variable) @variable.parameter

[
  (directive_location)
  (operation_type)
] @keyword

[
  "query"
  "mutation"
  "subscription"
  "fragment"
  "on"
  "type"
  "interface"
  "union"
  "enum"
  "scalar"
  "input"
  "schema"
  "extend"
  "implements"
  "directive"
  "repeatable"
] @keyword

[
  (boolean_value)
  (null_value)
] @keyword

[
  (int_value)
  (float_value)
] @number

(string_value) @string
