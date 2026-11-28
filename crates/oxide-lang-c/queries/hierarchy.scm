; C++'s class hierarchy, for the gutter's implements / implemented markers
; (D-498). Captures: oxide_workbench::hierarchy_query. Markers go on a
; member's declaration in its class (not an out-of-class definition).
; `override` is optional in C++, so other methods of a class with bases
; are candidates, found by name in the bases.

; Classes and structs (with bodies), with their base classes.
(class_specifier name: (type_identifier) @name body: (_)) @type
(struct_specifier name: (type_identifier) @name body: (_)) @type
(class_specifier
  (base_class_clause [(type_identifier) (qualified_identifier) (template_type)] @super)) @type
(struct_specifier
  (base_class_clause [(type_identifier) (qualified_identifier) (template_type)] @super)) @type

; `override` certainly overrides.
(field_declaration
  declarator: (function_declarator
    declarator: (field_identifier) @name
    (virtual_specifier "override"))) @member.overriding
(function_definition
  declarator: (function_declarator
    declarator: (field_identifier) @name
    (virtual_specifier "override"))) @member.overriding

; A pure virtual (`= 0`) is implemented below; a virtual, overridden.
(field_declaration
  "virtual"
  declarator: (function_declarator declarator: (field_identifier) @name)
  default_value: (number_literal)) @member.abstract
(field_declaration
  "virtual"
  declarator: (function_declarator declarator: (field_identifier) @name)) @member.overridable
(function_definition
  "virtual"
  declarator: (function_declarator declarator: (field_identifier) @name)) @member.overridable

; Any other method may override a base's virtual.
(field_declaration_list
  (field_declaration declarator: (function_declarator declarator: (field_identifier) @name)) @member)
(field_declaration_list
  (function_definition declarator: (function_declarator declarator: (field_identifier) @name)) @member)
