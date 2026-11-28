; Ruby highlights for OxIDE (D-529), from tree-sitter-ruby's (MIT, see
; LICENSE-tree-sitter-ruby), modified: reordered for OxIDE's first-match
; rule (specific patterns before generic ones), upstream's catch-all
; `(identifier) @variable` dropped, and coloured as RubyMine does
; (`nil`/`true`/`false`, `self` and the core declarations such as
; `attr_accessor` and `require` as keywords; instance variables as fields;
; symbols and hash keys alike).

(comment) @comment

; Strings, symbols, regexes; their escapes and interpolations.
(escape_sequence) @escape
(interpolation
  "#{" @punctuation.special
  "}" @punctuation.special)
[
  (string_content)
  (heredoc_content)
  (bare_string)
  (subshell)
  (heredoc_beginning)
  (heredoc_end)
  (character)
] @string
(string "\"" @string)
[
  (simple_symbol)
  (delimited_symbol)
  (hash_key_symbol)
  (bare_symbol)
] @string.special.symbol
(pair key: (hash_key_symbol) ":" @string.special.symbol)
(regex) @string.special.regex

[
  (integer)
  (float)
  (rational)
  (complex)
] @number

[
  (nil)
  (true)
  (false)
  (self)
  (super)
] @keyword

[
  "alias"
  "and"
  "begin"
  "BEGIN"
  "break"
  "case"
  "class"
  "def"
  "do"
  "else"
  "elsif"
  "end"
  "END"
  "ensure"
  "for"
  "if"
  "in"
  "module"
  "next"
  "not"
  "or"
  "redo"
  "rescue"
  "retry"
  "return"
  "then"
  "undef"
  "unless"
  "until"
  "when"
  "while"
  "yield"
  "defined?"
] @keyword

(file) @constant.builtin
(line) @constant.builtin
(encoding) @constant.builtin

; Declarations Ruby writes as method calls: keywords, as RubyMine has them.
((identifier) @keyword
  (#match? @keyword "^(private|protected|public|module_function|private_constant|private_class_method|public_class_method)$"))
(call
  method: (identifier) @keyword
  (#match? @keyword "^(attr_accessor|attr_reader|attr_writer|include|extend|prepend|require|require_relative|load|raise|using|refine|define_method|alias_method)$"))

; Definitions.
(method name: (_) @function)
(singleton_method name: (_) @function)
(alias (identifier) @function)
(setter (identifier) @function)

; Classes and modules where they're named, and other constants.
(class name: (constant) @type)
(class name: (scope_resolution name: (constant) @type))
(module name: (constant) @type)
(module name: (scope_resolution name: (constant) @type))
(superclass (constant) @type)
((constant) @constant
  (#match? @constant "^[A-Z][A-Z0-9_]+$"))
(constant) @type

; Calls: Kernel's own first.
((identifier) @function.builtin
  (#match? @function.builtin "^(puts|print|p|pp|format|sprintf|lambda|proc|loop|catch|throw|freeze|block_given\\?)$"))
(call
  method: [(identifier) (constant)] @function.method)

; Variables.
[
  (instance_variable)
  (class_variable)
] @property
(global_variable) @variable.builtin

(block_parameter (identifier) @variable.parameter)
(block_parameters (identifier) @variable.parameter)
(destructured_parameter (identifier) @variable.parameter)
(hash_splat_parameter (identifier) @variable.parameter)
(lambda_parameters (identifier) @variable.parameter)
(method_parameters (identifier) @variable.parameter)
(splat_parameter (identifier) @variable.parameter)
(keyword_parameter name: (identifier) @variable.parameter)
(optional_parameter name: (identifier) @variable.parameter)
