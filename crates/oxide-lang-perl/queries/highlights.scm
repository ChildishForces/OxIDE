; Perl highlights for OxIDE (D-531), from tree-sitter-perl's
; queries/highlights.scm (MIT, LICENSE-tree-sitter-perl), modified: Neovim's
; capture names mapped to OxIDE's (`@include`, `@repeat`, `@conditional`…
; as keywords), its Lua predicate and error and punctuation captures
; dropped, reordered for first-match (built-ins before functions), POD as
; doc comments.

(comment) @comment
(pod) @comment.documentation
(data_section) @comment
(eof_marker) @keyword

[
  "use" "no" "require" "package" "class" "role"
  "if" "elsif" "unless" "else"
  "while" "until" "for" "foreach" "continue"
  "try" "catch" "finally" "return"
  "sub" "method" "async" "extended"
  "defer" "do" "eval"
  "my" "our" "local" "dynamically" "state" "field"
  "last" "next" "redo" "goto"
  "undef" "await"
  "or" "xor" "and" "not"
  "eq" "ne" "cmp" "lt" "le" "ge" "gt" "isa"
] @keyword
[ "map" "grep" "sort" ] @function.builtin
(phaser_statement phase: _ @keyword)
(class_phaser_statement phase: _ @keyword)
(yadayada) @keyword

[
  (number)
  (version)
] @number

[(escape_sequence) (escaped_delimiter)] @string.escape
[
  (quoted_regexp)
  (match_regexp)
  (regexp_content)
] @string.regexp
[
  (string_literal)
  (interpolated_string_literal)
  (quoted_word_list)
  (command_string)
  (heredoc_content)
  (replacement)
  (transliteration_content)
] @string
[
  (heredoc_token)
  (command_heredoc_token)
  (heredoc_end)
] @label
(autoquoted_bareword) @string.special

(use_statement (package) @type)
(package_statement (package) @type)
(class_statement (package) @type)
(require_expression (bareword) @type)
(relational_expression operator: "isa" right: (bareword) @type)
(method_call_expression invocant: (bareword) @type)

(subroutine_declaration_statement name: (bareword) @function)
(method_declaration_statement name: (bareword) @function)
(attribute_name) @annotation
(attribute_value) @string
(statement_label label: _ @label)

(func0op_call_expression function: _ @function.builtin)
(func1op_call_expression function: _ @function.builtin)
((function) @function.builtin
  (#match? @function.builtin "^(accept|atan2|bind|binmode|bless|chdir|chmod|chomp|chop|chown|close|connect|croak|carp|confess|defined|delete|die|each|exec|exists|exit|flock|glob|index|join|keys|kill|lc|length|link|listen|local|mkdir|open|opendir|pack|pipe|pop|print|printf|push|read|readline|ref|rename|reverse|rindex|say|scalar|seek|select|shift|sleep|splice|split|sprintf|stat|substr|system|time|uc|unlink|unpack|unshift|values|wait|waitpid|wantarray|warn)$"))
(function_call_expression (function) @function.method)
(method_call_expression (method) @function.method)
(function) @function

((varname) @variable.builtin
  (#match? @variable.builtin "^((ENV|ARGV|INC|ARGVOUT|SIG|STDIN|STDOUT|STDERR)|[_ab0]|\\W|\\d+|\\^.*)$"))
(filehandle) @variable.builtin
