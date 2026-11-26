; JavaScript's parameters (not TypeScript's, which wraps them in
; `required_parameter`; see typescript.scm). Before the rest.
; From tree-sitter-javascript 0.25.0's highlights-params.scm (MIT; see
; LICENSE-tree-sitter-javascript), unchanged.

(formal_parameters
  [
    (identifier) @variable.parameter
    (array_pattern
      (identifier) @variable.parameter)
    (object_pattern
      [
        (pair_pattern value: (identifier) @variable.parameter)
        (shorthand_property_identifier_pattern) @variable.parameter
      ])
  ])

