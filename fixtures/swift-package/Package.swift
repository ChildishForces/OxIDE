// swift-tools-version: 6.0
// A small SwiftPM package for OxIDE's Swift profile (D-332): a library,
// an executable using it, and tests in XCTest and swift-testing.
import PackageDescription

let package = Package(
    name: "Greeter",
    platforms: [.macOS(.v14), .iOS(.v17)],
    products: [
        .library(name: "Greeter", targets: ["Greeter"]),
        .executable(name: "greet", targets: ["greet"]),
    ],
    targets: [
        .target(name: "Greeter"),
        .executableTarget(name: "greet", dependencies: ["Greeter"]),
        .testTarget(name: "GreeterTests", dependencies: ["Greeter"]),
    ]
)
