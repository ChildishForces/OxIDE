#if canImport(SwiftUI)
import SwiftUI

/// A card showing a greeting, with a button that changes it.
public struct GreetingCard: View {
    let name: String
    @State private var polite = true

    public init(name: String) {
        self.name = name
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(Greeter(polite: polite).greet(name))
                .font(.title2)
            Badge(text: polite ? "Polite" : "Casual")
            Button(polite ? "Be casual" : "Be polite") { polite.toggle() }
        }
        .padding(20)
    }
}

/// Only this file sees it: previews must still reach it.
private struct Badge: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.caption)
            .padding(.horizontal, 8)
            .padding(.vertical, 2)
            .background(.blue.opacity(0.2), in: Capsule())
    }
}

#Preview("Card") {
    GreetingCard(name: "Steve")
}

#Preview("Badge", traits: .sizeThatFitsLayout) {
    @Previewable @State var text = "Badge"
    Badge(text: text)
}
#endif
