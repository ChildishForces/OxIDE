; HTTP request files' bodies for OxIDE (D-531), from tree-sitter-http's
; queries/injections.scm (MIT): JSON, XML and GraphQL bodies in their
; languages. Its comment and script injections are dropped (no `comment`
; grammar here; `#offset!` isn't supported).

((json_body) @injection.content
  (#set! injection.language "json"))

((xml_body) @injection.content
  (#set! injection.language "xml"))

((graphql_data) @injection.content
  (#set! injection.language "graphql"))
