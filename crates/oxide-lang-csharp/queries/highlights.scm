; C#, after tree-sitter-c-sharp's `queries/highlights.scm` (MIT,
; LICENSE-tree-sitter-c-sharp), modified for OxIDE's first-match rule
; (specific patterns first; upstream's leading `(identifier) @variable`
; dropped, which would win everywhere) and the colours of IntelliJ's
; Darcula as Rider uses them: declarations and calls of methods as
; functions, types and type-like names, properties, fields, enum members
; and constants, attributes as annotations, `///` doc comments, contextual
; keywords (`var`, `get`, `value`) as keywords, `{ }` in interpolated
; strings, preprocessor lines, .NET 10's file-based app directives.

((comment) @comment.documentation
  (#match? @comment.documentation "^///"))
(comment) @comment

; `#region`, `#if DEBUG`, `#nullable enable`, `#pragma`
[
  (preproc_region)
  (preproc_endregion)
  (preproc_if)
  (preproc_elif)
  (preproc_else)
  (preproc_define)
  (preproc_undef)
  (preproc_nullable)
  (preproc_pragma)
  (preproc_warning)
  (preproc_error)
  (preproc_line)
] @keyword

; File-based apps: `#!`, `#:package Name@1.0`, `#:property Name=Value`
(shebang_directive) @comment
(ignored_directive
  "#:" @keyword)
(directive_kind) @keyword
(directive_name) @property
(directive_value) @string

; Attributes: `[Fact]`, `[JsonProperty("x")]`
(attribute
  name: (identifier) @annotation)
(attribute
  name: (qualified_name
    name: (identifier) @annotation))

; Declarations
(method_declaration
  name: (identifier) @function)
(local_function_statement
  name: (identifier) @function)
(constructor_declaration
  name: (identifier) @type)
(destructor_declaration
  name: (identifier) @type)
(class_declaration
  name: (identifier) @type)
(interface_declaration
  name: (identifier) @type)
(struct_declaration
  name: (identifier) @type)
(record_declaration
  name: (identifier) @type)
(enum_declaration
  name: (identifier) @type)
(delegate_declaration
  name: (identifier) @type)
(type_parameter
  (identifier) @type.parameter)
(property_declaration
  name: (identifier) @property)
(event_declaration
  name: (identifier) @property)
(enum_member_declaration
  name: (identifier) @constant)
(field_declaration
  (variable_declaration
    (variable_declarator
      name: (identifier) @field)))

; Namespaces and usings stay plain, as in Rider.
(namespace_declaration
  name: (_) @module)
(file_scoped_namespace_declaration
  name: (_) @module)

; Calls: `Foo()`, `x.Foo()`, `Foo<T>()`
(invocation_expression
  function: (member_access_expression
    name: (identifier) @function))
(invocation_expression
  function: (member_access_expression
    name: (generic_name
      (identifier) @function)))
(invocation_expression
  function: (identifier) @function)
(invocation_expression
  function: (generic_name
    (identifier) @function))

; `nameof(x)` is a keyword in all but name.
((identifier) @keyword
  (#match? @keyword "^(nameof|value)$"))

; Types where a type goes
(predefined_type) @keyword
(implicit_type) @keyword
(object_creation_expression
  type: (identifier) @type)
(object_creation_expression
  type: (generic_name
    (identifier) @type))
(generic_name
  (identifier) @type)
(type_parameter_constraints_clause
  (identifier) @type.parameter)
(base_list
  (identifier) @type)
(type_argument_list
  (identifier) @type)
(as_expression
  right: (identifier) @type)
(is_expression
  right: (identifier) @type)
(typeof_expression
  (identifier) @type)
(_
  type: (identifier) @type)
(_
  returns: (identifier) @type)

; Members: `x.Name` (PascalCase: a property, as Rider colours them)
(member_access_expression
  name: (identifier) @property
  (#match? @property "^[A-Z]"))
((identifier) @constant
  (#match? @constant "^[A-Z][A-Z0-9_]+$"))

(parameter
  name: (identifier) @variable.parameter)

; Literals
[
  (boolean_literal)
  (null_literal)
] @keyword
[
  (real_literal)
  (integer_literal)
] @number
(escape_sequence) @string.escape
(interpolation_brace) @punctuation.special
[
  (character_literal)
  (string_literal)
  (raw_string_literal)
  (verbatim_string_literal)
  (interpolation_start)
  (interpolation_quote)
  (string_content)
  (raw_string_content)
] @string

; Keywords
[
  (modifier)
  "this"
  "base"
  "add"
  "alias"
  "as"
  "break"
  "case"
  "catch"
  "checked"
  "class"
  "continue"
  "default"
  "delegate"
  "do"
  "else"
  "enum"
  "event"
  "explicit"
  "extern"
  "finally"
  "for"
  "foreach"
  "global"
  "goto"
  "if"
  "implicit"
  "interface"
  "is"
  "lock"
  "namespace"
  "notnull"
  "operator"
  "params"
  "return"
  "remove"
  "sizeof"
  "stackalloc"
  "struct"
  "switch"
  "throw"
  "try"
  "typeof"
  "unchecked"
  "using"
  "while"
  "new"
  "await"
  "in"
  "yield"
  "get"
  "set"
  "when"
  "out"
  "ref"
  "from"
  "where"
  "select"
  "record"
  "init"
  "with"
  "let"
  "unsafe"
] @keyword
