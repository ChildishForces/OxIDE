; Ruby's injections for OxIDE (D-531): a regex literal's pattern as a
; regular expression.
((regex
  (string_content) @injection.content)
  (#set! injection.language "regex"))
