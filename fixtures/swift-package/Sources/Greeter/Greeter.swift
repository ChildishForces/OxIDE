/// Says hello, politely or not.
public struct Greeter: Sendable {
    public var polite: Bool

    public init(polite: Bool = true) {
        self.polite = polite
    }

    /// A greeting for `name`.
    public func greet(_ name: String) -> String {
        polite ? "Hello, \(name)." : "Hi \(name)!"
    }
}
