; JavaScript's and TypeScript's injections for OxIDE (D-531): a regex
; literal's pattern as a regular expression.
((regex
  pattern: (regex_pattern) @injection.content)
  (#set! injection.language "regex"))
