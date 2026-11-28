; The shapes OxIDE's own ⌥Enter intentions work on, for Swift (D-512).
; Captures: oxide_workbench::intentions_query. Branches are `statements`
; (inside the braces). Only an if with one plain condition is matched: the
; condition its first child, right before its branch (`if a, b` and
; `if let` aren't).

(if_statement . condition: (_) @if.condition . (statements) @if.then) @if
(if_statement
  . condition: (_) @if.condition . (statements) @if.then
  . (else) . (statements) @if.else) @if
(if_statement
  . condition: (_) @if.condition . (statements) @if.then
  . (else) . (if_statement) @if.elseif) @if

(ternary_expression
  condition: (_) @ternary.condition
  if_true: (_) @ternary.then
  if_false: (_) @ternary.else) @ternary

(comparison_expression lhs: (_) @binary.left op: _ @binary.operator rhs: (_) @binary.right) @binary
(equality_expression lhs: (_) @binary.left op: _ @binary.operator rhs: (_) @binary.right) @binary
(conjunction_expression lhs: (_) @binary.left op: _ @binary.operator rhs: (_) @binary.right) @binary
(disjunction_expression lhs: (_) @binary.left op: _ @binary.operator rhs: (_) @binary.right) @binary
(prefix_expression operation: (bang) target: (_) @not.operand) @not
; tree-sitter-swift reads `!(x)` as a call of `!`: a not, its argument
; list parentheses.
(call_expression (bang) (call_suffix (value_arguments . (value_argument value: (_) @not.operand) .))) @not
(call_expression (bang) (call_suffix (value_arguments . (value_argument value: (_) @paren.inner) @paren .)))
(call_expression (bang) (call_suffix (value_arguments . (value_argument) @paren.inner .) @paren))
(call_expression (bang) (call_suffix (value_arguments) @paren.inner) @paren)
(tuple_expression . value: (_) @paren.inner .) @paren
((boolean_literal) @true (#eq? @true "true"))
((boolean_literal) @false (#eq? @false "false"))

; Calls (not `!( … )`), assignments, `try`, `await`.
(call_expression . [(simple_identifier) (navigation_expression) (call_expression) (self_expression)]) @effect
[
  (assignment)
  (try_expression)
  (await_expression)
] @effect

((control_transfer_statement result: (_) @return.value) @return
  (#match? @return "^return"))
(statements
  (assignment target: (_) @assign.target "=" result: (_) @assign.value) @assign)

; Unwrap/Remove (D-507).
(if_statement . condition: (_) . (statements) @unwrap.body) @unwrap
((if_statement (else) . (statements) @unwrap.body) @unwrap
  (#set! title "else"))
(while_statement (statements) @unwrap.body) @unwrap
(repeat_while_statement (statements) @unwrap.body) @unwrap
(for_statement (statements) @unwrap.body) @unwrap
(do_statement . (statements) @unwrap.body) @unwrap
