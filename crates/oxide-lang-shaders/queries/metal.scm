; Metal Shading Language: C++ with address spaces and function kinds. These
; patterns, then C++'s and C's (oxide-lang-c), on the C++ grammar. OxIDE's
; own: Metal's qualifiers as keywords (the grammar reads them as names),
; `[[attributes]]` as annotations, as Xcode colours them.

((identifier) @keyword
  (#match? @keyword "^(kernel|vertex|fragment|device|constant|threadgroup|thread|threadgroup_imageblock|ray_data|object_data|visible|stitchable|mesh|object)$"))
((type_identifier) @keyword
  (#match? @keyword "^(kernel|vertex|fragment|device|constant|threadgroup|thread|threadgroup_imageblock|ray_data|object_data|visible|stitchable|mesh|object)$"))

(attribute_declaration
  (attribute
    name: (identifier) @annotation))
