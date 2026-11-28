; Go's injections for OxIDE (D-531): the pattern given to `regexp`'s
; functions, as a regular expression.
((call_expression
  function: (selector_expression
    operand: (identifier) @_pkg
    field: (field_identifier) @_fn)
  arguments: (argument_list
    .
    [
      (raw_string_literal (raw_string_literal_content) @injection.content)
      (interpreted_string_literal (interpreted_string_literal_content) @injection.content)
    ]))
  (#eq? @_pkg "regexp")
  (#match? @_fn "^(Compile|MustCompile|CompilePOSIX|MustCompilePOSIX|MatchString|Match)$")
  (#set! injection.language "regex"))
