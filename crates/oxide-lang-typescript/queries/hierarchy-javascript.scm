; JavaScript's class hierarchy, for the gutter's implements / implemented
; markers (D-492). Captures: oxide_workbench::hierarchy_query. Classes only:
; JavaScript has no interfaces.

(class_declaration
  name: (identifier) @name
  (class_heritage [(identifier) (member_expression)] @super)?) @type

; Methods may be overridden, and may override their class's superclass's
; (candidates, found by name). Private (`#m`) ones can't be.
(class_body
  (method_definition name: (property_identifier) @name) @member.overridable
  (#not-eq? @name "constructor"))
