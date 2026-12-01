; HTTP request files for OxIDE (D-531), from tree-sitter-http's
; queries/highlights.scm (MIT, LICENSE-tree-sitter-http), modified:
; reordered for first-match (comments first), Neovim's spell capture
; dropped, names mapped to OxIDE's (methods as keywords, the URL as a link,
; headers as fields, `{{ }}` as template punctuation).

[
  (comment)
  (request_separator)
] @comment

; Response references (`<> file`, D-801): links, as IntelliJ shows them.
((xml_body) @markup.link.url
  (#match? @markup.link.url "^<>"))

(method) @keyword
(request
  url: (_) @markup.link.url)
(http_version) @constant
(header
  name: (_) @property)
(header
  ":" @punctuation.delimiter)
(variable_declaration
  name: (identifier) @variable)
(variable_declaration
  "=" @operator)
[
  "{{"
  "}}"
] @punctuation.special
(status_code) @number
(status_text) @string
(external_body
  path: (_) @string)
