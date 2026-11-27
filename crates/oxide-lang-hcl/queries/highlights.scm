; HCL and Terraform: OxIDE's own query for tree-sitter-hcl (Apache-2.0,
; LICENSE-tree-sitter-hcl; it ships none), in the colours of IntelliJ's
; HCL and Terraform support: a block's type (`resource`, `variable`) as a
; keyword and its labels as strings; attributes and object keys as
; properties; functions; Terraform's named values (`var`, `local`,
; `module`, `data`, `each`, `count`, `path`, `self`, `terraform`) as
; keywords; `${ }` and `%{ }` in the keyword colour inside strings.
; First match wins: specific patterns first.

(comment) @comment

; Blocks: `resource "aws_instance" "web" {`
(block
  .
  (identifier) @keyword)
(block
  (string_lit) @string)

(attribute
  .
  (identifier) @property)
(object_elem
  key: (expression
    (variable_expr
      .
      (identifier) @property)))

(function_call
  .
  (identifier) @function)

; Named values: `var.region`, `each.key`
((variable_expr
  .
  (identifier) @keyword)
  (#match? @keyword "^(var|local|module|data|each|count|path|self|terraform)$"))
(get_attr
  (identifier) @property)

; `for` expressions and template directives
[
  "for"
  "in"
  "if"
  "else"
  "endif"
  "endfor"
] @keyword
[
  (template_interpolation_start)
  (template_interpolation_end)
  (template_directive_start)
  (template_directive_end)
  (strip_marker)
] @punctuation.special

[
  (bool_lit)
  (null_lit)
] @keyword
(numeric_lit) @number

; Strings: their text, not what's interpolated
[
  (quoted_template_start)
  (quoted_template_end)
  (template_literal)
  (heredoc_start)
  (heredoc_identifier)
] @string
