// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "Shared",
    platforms: [.macOS(.v14), .iOS(.v17)],
    products: [.library(name: "Shared", targets: ["Shared"])],
    targets: [.target(name: "Shared")]
)
