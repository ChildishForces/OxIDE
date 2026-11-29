# Icons

- `class`, `interface`, `enum`, `method`, `function`, `property`, `field`,
  `variable`, `constant`, `record` and `annotation`: IntelliJ IDEA
  Community's New UI ("expui") `nodes/` icons, dark variants, from
  [`platform/icons/src/expui`](https://github.com/JetBrains/intellij-community/tree/master/platform/icons/src/expui).
  Apache License 2.0 (`LICENSE-intellij.txt`, with IntelliJ's
  `NOTICE-intellij.txt`). **Modified:** renamed (the `_dark` suffix
  dropped); contents unchanged. Swift symbols use them as AppCode did:
  `class` for classes and actors, `record` for structs, `interface` for
  protocols, `annotation` for macros (`#Preview`).
- `extension.svg`: the archived intellij-rust plugin's `nodes/impl`
  (MIT, `LICENSE-intellij-rust.txt`), renamed; for extensions.
- `swiftFile.svg`: OxIDE's own, a bird in the file-type icons' style
  (not Apple's Swift logo).
- `xcodeproj.svg`: OxIDE's own (also in `oxide-lang-swift`'s tooling (`src/tooling/swift`)), the
  Xcode run configuration type's icon (D-338).


## From the swift tooling (ADR 0021)

# Icons

- `library.svg` and `plugin.svg`: IntelliJ IDEA Community's New UI
  ("expui") `nodes/library` and `nodes/plugin`, dark variants
  ([`platform/icons/src/expui`](https://github.com/JetBrains/intellij-community/tree/master/platform/icons/src/expui)),
  Apache License 2.0 (`LICENSE-intellij.txt`, with IntelliJ's
  `NOTICE-intellij.txt`). **Modified:** renamed (the `_dark` suffix
  dropped); contents unchanged. Library products and dependencies, and
  plugin targets.
- `swiftPackage.svg` (a package: `Package.swift`, the tree's package),
  `packageResolved.svg` (`Package.resolved`) and
  `swiftPackageToolWindow.svg` (the Swift Package tool window's stripe
  icon): OxIDE's own, a cube in the expui style.
- `xcodeproj.svg` and `xcworkspace.svg` (an Xcode project and workspace in
  the Swift Package window's Xcode section, D-336): OxIDE's own, in the
  expui style.
- `targetBin.svg`, `targetLib.svg`, `targetTest.svg`: OxIDE's own (also in
  `oxide-lang-rust`'s tooling (`src/tooling/rust`)), a target's kind.
