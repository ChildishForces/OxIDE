; Kotlin's type hierarchy, for the gutter's implements / implemented
; markers (D-495). Captures: oxide_workbench::hierarchy_query. In Kotlin a
; member implements or overrides one only with `override`, so there are no
; candidates.

; Interfaces first: they're `class_declaration`s too.
(class_declaration "interface" name: (identifier) @name) @interface
(class_declaration name: (identifier) @name) @type
; Objects implement, but nothing derives from them.
(object_declaration) @implementation

; Supertypes: an interface by name, a superclass by its constructor call.
(class_declaration
  (delegation_specifiers (delegation_specifier (user_type) @super))) @type
(class_declaration
  (delegation_specifiers (delegation_specifier (constructor_invocation (user_type) @super)))) @type
(object_declaration
  (delegation_specifiers (delegation_specifier (user_type) @super))) @implementation
(object_declaration
  (delegation_specifiers (delegation_specifier (constructor_invocation (user_type) @super)))) @implementation

; `override` certainly implements or overrides one.
(function_declaration
  (modifiers (member_modifier "override")) name: (identifier) @name) @member.overriding
((property_declaration
  (modifiers (member_modifier "override")) (variable_declaration (identifier) @name)) @member.overriding
  (#set! what "property"))

; An interface's members: a body (or getter) is a default.
(class_declaration "interface" (class_body
  (function_declaration name: (identifier) @name (function_body)) @member.provided))
(class_declaration "interface" (class_body
  (function_declaration name: (identifier) @name) @member))
(class_declaration "interface" (class_body
  (property_declaration (variable_declaration (identifier) @name)) @member
  (#set! what "property")))

; A class's: `abstract` is implemented below, `open` overridden.
(function_declaration
  (modifiers (inheritance_modifier "abstract")) name: (identifier) @name) @member.abstract
((property_declaration
  (modifiers (inheritance_modifier "abstract")) (variable_declaration (identifier) @name)) @member.abstract
  (#set! what "property"))
(function_declaration
  (modifiers (inheritance_modifier "open")) name: (identifier) @name) @member.overridable
((property_declaration
  (modifiers (inheritance_modifier "open")) (variable_declaration (identifier) @name)) @member.overridable
  (#set! what "property"))
