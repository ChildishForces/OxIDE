; Swift highlights for OxIDE (D-331).
;
; Derived from tree-sitter-swift 0.7.4 queries/highlights.scm
; Copyright (c) 2021 alex-pinkus, MIT licence (see LICENSE-tree-sitter-swift
; next to this file). Modified by OxIDE:
; - reordered for the FIRST pattern that captures a node to win (upstream is
;   written for Neovim, where the last one does): doc comments before
;   comments, declarations and calls before plain identifiers, attributes and
;   macros before types;
; - IntelliJ/AppCode's choices: attributes and property wrappers (`@State`)
;   as annotations, `#Preview`/`#expect` as macros, capitalised calls
;   (`Text(…)`, `VStack {…}`) as types, members as properties, declaration
;   kinds and modifiers as keywords; operators and punctuation left plain;
; - Neovim-only captures (`@spell`, `@keyword.coroutine`, …) renamed or
;   dropped.

; Comments: doc comments first.

((comment) @comment.documentation
  (#match? @comment.documentation "^///([^/]|$)"))
((multiline_comment) @comment.documentation
  (#match? @comment.documentation "^/[*][*][^*]"))
[
  (comment)
  (multiline_comment)
] @comment

(shebang_line) @comment

; Strings: interpolation delimiters as keywords (as IntelliJ), escapes.

(str_escaped_char) @string.escape
(line_string_literal
  [
    "\\("
    ")"
  ] @punctuation.special)
(multi_line_string_literal
  [
    "\\("
    ")"
  ] @punctuation.special)
(raw_str_interpolation
  [
    (raw_str_interpolation_start)
    ")"
  ] @punctuation.special)
[
  (line_str_text)
  (multi_line_str_text)
  (raw_str_part)
  (raw_str_end_part)
  (raw_str_continuing_indicator)
  "\""
  "\"\"\""
] @string
(regex_literal) @string

; Macros: `#Preview`, `#expect`, `#if`, `#available`.

(macro_invocation
  "#" @function.macro
  (simple_identifier) @function.macro)
(macro_declaration
  (simple_identifier) @function.macro)
(directive) @keyword
[
  (diagnostic)
  (availability_condition)
  (playground_literal)
  (key_path_string_expression)
  (selector_expression)
  (external_macro_definition)
] @function.macro
(special_literal) @function.macro

; Attributes and property wrappers: `@MainActor`, `@State`, `@escaping`.

(attribute
  "@" @attribute
  (user_type
    (type_identifier) @attribute))
(attribute
  "@" @attribute)

; Declarations.

(function_declaration
  name: (simple_identifier) @function)
(protocol_function_declaration
  name: (simple_identifier) @function)
(macro_declaration
  "macro" @keyword)
(init_declaration
  "init" @keyword)
(deinit_declaration
  "deinit" @keyword)
(subscript_declaration
  "subscript" @keyword)
(enum_entry
  name: (simple_identifier) @constant)
(class_declaration
  name: (type_identifier) @type)
(protocol_declaration
  name: (type_identifier) @type)
(typealias_declaration
  name: (type_identifier) @type)
(associatedtype_declaration
  name: (type_identifier) @type)
(type_parameter
  (type_identifier) @type.parameter)

; Parameters: the argument label (external name) and the name.

(parameter
  external_name: (simple_identifier) @variable.parameter)
(parameter
  name: (simple_identifier) @variable.parameter)
(lambda_parameter
  name: (simple_identifier) @variable.parameter)

; Calls: a capitalised callee is a type being built (`Text("…")`,
; `VStack { … }`); `.foo()` and `a.b.foo()` are methods.

((call_expression
  (simple_identifier) @type)
  (#match? @type "^[A-Z]"))
(call_expression
  (simple_identifier) @function)
(call_expression
  (navigation_expression
    suffix: (navigation_suffix
      suffix: (simple_identifier) @function.method)))
(call_expression
  (prefix_expression
    target: (simple_identifier) @function.method))
((navigation_expression
  target: (simple_identifier) @type)
  (#match? @type "^[A-Z]"))

; Members: properties of types, `x.member`, `.member` and argument labels.

(class_body
  (property_declaration
    name: (pattern
      bound_identifier: (simple_identifier) @property)))
(protocol_property_declaration
  name: (pattern
    bound_identifier: (simple_identifier) @property))
(navigation_suffix
  suffix: (simple_identifier) @property)
(prefix_expression
  operation: "."
  target: (simple_identifier) @property)
(value_argument
  name: (value_argument_label
    (simple_identifier) @label))
(statement_label) @label

; Types.

(type_identifier) @type

; Literals.

[
  (integer_literal)
  (hex_literal)
  (oct_literal)
  (bin_literal)
  (real_literal)
] @number
(boolean_literal) @boolean
(nil_literal) @keyword
[
  (self_expression)
  (super_expression)
] @keyword

; Keywords.

[
  "func"
  "import"
  "return"
  "let"
  "var"
  "case"
  "protocol"
  "extension"
  "enum"
  "struct"
  "class"
  "actor"
  "typealias"
  "associatedtype"
  "operator"
  "precedencegroup"
  "indirect"
  "nonisolated"
  "override"
  "convenience"
  "required"
  "some"
  "any"
  "weak"
  "unowned"
  "didSet"
  "willSet"
  "async"
  "await"
  "if"
  "guard"
  "switch"
  "for"
  "in"
  "while"
  "repeat"
  "continue"
  "break"
  "do"
  "fallthrough"
  "get"
  "set"
  "_modify"
  (throws)
  (throw_keyword)
  (catch_keyword)
  (try_operator)
  (where_keyword)
  (else)
  (as_operator)
  (default_keyword)
  (visibility_modifier)
  (member_modifier)
  (function_modifier)
  (property_modifier)
  (parameter_modifier)
  (inheritance_modifier)
  (mutation_modifier)
  (ownership_modifier)
  (property_behavior_modifier)
] @keyword
(unsafe_expression
  "unsafe" @keyword)
(wildcard_pattern) @keyword
