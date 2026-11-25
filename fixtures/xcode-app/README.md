# xcode-app

A small macOS app for OxIDE's Xcode support (ADR 0016, D-336): a
workspace around one project with an app (`Notes`, synchronized folders,
`#Preview`), its unit tests (`NotesTests`, synchronized), a group-based
framework (`NotesKit`, files listed in the project) and a local package
(`Packages/Shared`). `project.pbxproj` was written by hand (D-336), in
Xcode 16's format (`objectVersion = 77`); signed to run locally.
