; The shapes OxIDE's own ⌥Enter intentions work on, for Java (D-514).
; Captures: oxide_workbench::intentions_query. With OxIDE's Java server
; running, IntelliJ's own intentions are listed and these are deduped.

(if_statement
  condition: (parenthesized_expression (_) @if.condition)
  consequence: (_) @if.then) @if
(if_statement
  condition: (parenthesized_expression (_) @if.condition)
  consequence: (_) @if.then
  alternative: (block) @if.else) @if
(if_statement
  condition: (parenthesized_expression (_) @if.condition)
  consequence: (_) @if.then
  alternative: (if_statement) @if.elseif) @if

(ternary_expression
  condition: (_) @ternary.condition
  consequence: (_) @ternary.then
  alternative: (_) @ternary.else) @ternary

(binary_expression left: (_) @binary.left operator: _ @binary.operator right: (_) @binary.right) @binary
(unary_expression operator: "!" operand: (_) @not.operand) @not
(parenthesized_expression (_) @paren.inner) @paren
(true) @true
(false) @false

[
  (method_invocation)
  (object_creation_expression)
  (assignment_expression)
  (update_expression)
] @effect

(return_statement (_) @return.value) @return
(expression_statement
  (assignment_expression left: (_) @assign.target operator: "=" right: (_) @assign.value)) @assign

; Unwrap/Remove (D-507).
(if_statement consequence: (block) @unwrap.body) @unwrap
((if_statement alternative: (block) @unwrap.body) @unwrap
  (#set! title "else"))
(while_statement body: (block) @unwrap.body) @unwrap
(do_statement body: (block) @unwrap.body) @unwrap
(for_statement body: (block) @unwrap.body) @unwrap
(enhanced_for_statement body: (block) @unwrap.body) @unwrap
(try_statement body: (block) @unwrap.body) @unwrap
(synchronized_statement body: (block) @unwrap.body) @unwrap
