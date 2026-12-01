; HTTP request files' bodies for OxIDE (D-531), from tree-sitter-http's
; queries/injections.scm (MIT): JSON, XML and GraphQL bodies in their
; languages. Its comment and script injections are dropped (no `comment`
; grammar here; `#offset!` isn't supported).

((json_body) @injection.content
  (#set! injection.language "json"))

; Not a response reference (`<> file`, which the grammar reads as an XML
; body; D-801).
((xml_body) @injection.content
  (#not-match? @injection.content "^<>")
  (#set! injection.language "xml"))

((graphql_data) @injection.content
  (#set! injection.language "graphql"))
