; C#'s type hierarchy, for the gutter's implements / implemented markers
; (D-494). Captures: oxide_workbench::hierarchy_query. Up: the base list's
; definitions, then a member by name (Roslyn's server has no "go to base");
; down: implementations.

; Types and interfaces, with their base lists (a base class and interfaces
; alike).
(interface_declaration
  name: (identifier) @name
  (base_list [(identifier) (generic_name) (qualified_name)] @super)?) @interface
(class_declaration
  name: (identifier) @name
  (base_list [(identifier) (generic_name) (qualified_name)] @super)?) @type
(struct_declaration
  name: (identifier) @name
  (base_list [(identifier) (generic_name) (qualified_name)] @super)?) @type
(record_declaration
  name: (identifier) @name
  (base_list [(identifier) (generic_name) (qualified_name)] @super)?) @type

; An interface's members: a default body is overridden, not implemented.
(interface_declaration body: (declaration_list
  (method_declaration name: (identifier) @name body: (_)) @member.provided))
(interface_declaration body: (declaration_list
  (method_declaration name: (identifier) @name) @member))
(interface_declaration body: (declaration_list
  (property_declaration name: (identifier) @name) @member
  (#set! what "property")))
(interface_declaration body: (declaration_list
  (event_field_declaration (variable_declaration (variable_declarator name: (identifier) @name))) @member
  (#set! what "event")))

; A type's members: `override` certainly overrides; `abstract` is
; implemented and `virtual` overridden below; any other may implement an
; interface's member (a candidate, found by name).
(declaration_list (method_declaration (modifier "override") name: (identifier) @name) @member.overriding)
(declaration_list (property_declaration (modifier "override") name: (identifier) @name) @member.overriding
  (#set! what "property"))
(declaration_list (method_declaration (modifier "abstract") name: (identifier) @name) @member.abstract)
(declaration_list (property_declaration (modifier "abstract") name: (identifier) @name) @member.abstract
  (#set! what "property"))
(declaration_list (method_declaration (modifier "virtual") name: (identifier) @name) @member.overridable)
(declaration_list (property_declaration (modifier "virtual") name: (identifier) @name) @member.overridable
  (#set! what "property"))
(declaration_list (method_declaration name: (identifier) @name) @member)
(declaration_list (property_declaration name: (identifier) @name) @member
  (#set! what "property"))
