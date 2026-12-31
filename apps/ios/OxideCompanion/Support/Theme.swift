// OxIDE desktop's look on the phone (D-1797297111): its theme's colours,
// its UI font (Inter) and its icons. All three come from the desktop's own
// files: `cargo xtask ios-core` resolves the colours from
// `crates/oxide-ui/themes/dark.toml` and `light.toml` into colour sets,
// copies the icons (recolored for light as the desktop does) into image
// sets, both in `Generated/Desktop.xcassets`, and copies Inter's faces to
// `Generated/Fonts`. The names here are the asset names it writes.

import CoreText
import SwiftUI
import UIKit

enum Oxide {
    // MARK: Colours (the theme key each is from, in `xtask/src/ios.rs`)

    static let background = Color("background")  // ui.background
    static let shell = Color("shell")  // ui.shell
    static let card = Color("card")  // ui.card
    static let popup = Color("popup")  // ui.popup
    static let popupBorder = Color("popupBorder")  // ui.popup_border
    static let shadow = Color("shadow")  // ui.shadow
    static let codeBlock = Color("codeBlock")  // ui.code_block
    static let fill = Color("fill")  // ui.fill
    static let fillStrong = Color("fillStrong")  // ui.fill_strong
    static let fillSubtle = Color("fillSubtle")  // ui.fill_subtle
    static let line = Color("line")  // ui.line
    static let tableHeader = Color("tableHeader")  // ui.table_header
    static let border = Color("border")  // ui.border
    static let borderStrong = Color("borderStrong")  // ui.border_strong
    static let text = Color("text")  // ui.text
    static let textLabel = Color("textLabel")  // ui.text_label
    static let textSecondary = Color("textSecondary")  // ui.text_secondary
    static let textMuted = Color("textMuted")  // ui.text_muted
    static let textSubtle = Color("textSubtle")  // ui.text_subtle
    static let textGrey = Color("textGrey")  // ui.text_grey
    static let accent = Color("accent")  // ui.accent
    static let checked = Color("checked")  // ui.checked
    static let error = Color("error")  // ui.error
    static let success = Color("success")  // ui.success
    static let warning = Color("warning")  // ui.warning
    static let attention = Color("attention")  // ui.attention
    static let link = Color("link")  // ui.link
    static let shimmer = Color("shimmer")  // ui.shimmer
    static let shimmerGlow = Color("shimmerGlow")  // ui.shimmer_glow
    static let prose = Color("prose")  // editor.popup_prose
    static let code = Color("code")  // editor.code
    static let added = Color("added")  // agent.added
    static let removed = Color("removed")  // agent.removed
    static let diffAdded = Color("diffAdded")  // agent.diff_added
    static let diffAddedText = Color("diffAddedText")  // agent.diff_added_text
    static let diffRemoved = Color("diffRemoved")  // agent.diff_removed
    static let diffRemovedText = Color("diffRemovedText")  // agent.diff_removed_text
    static let buttonText = Color("buttonText")  // button.text
    static let buttonDefault = Color("buttonDefault")  // button.default
    static let buttonDefaultText = Color("buttonDefaultText")  // button.default_text

    /// A project's tile colour, from its name, as the desktop picks it
    /// (`welcome::recent::colour_index`: djb2 over the name's bytes).
    static func projectColour(_ name: String) -> Color {
        let h = name.utf8.reduce(UInt32(5381)) { $0 &* 33 &+ UInt32($1) }
        return Color("projectIcon\(Int(h % 6) + 1)")
    }

    /// A project's initials, as the desktop's tile shows them: the first
    /// letters of its first two words, or the first two of its only one.
    static func initials(_ name: String) -> String {
        let words = name.split { !$0.isLetter && !$0.isNumber }
        let s: String =
            switch words.count {
            case 0: "?"
            case 1: String(words[0].prefix(2))
            default: String(words[0].prefix(1)) + String(words[1].prefix(1))
            }
        return s.uppercased()
    }

    // MARK: Type

    /// Inter's faces, by weight. The desktop's bold is 600; Inter ships 700
    /// as its nearest.
    enum Weight: String {
        case regular = "Inter-Regular"
        case medium = "Inter-Medium"
        case bold = "Inter-Bold"
    }

    /// The UI font at `size` points, scaled with Dynamic Type as `style`.
    /// The phone's sizes are the desktop's scaled up for reading at arm's
    /// length: its 13 px text is 16 pt here, its 12 px rows 14 pt.
    static func font(_ size: CGFloat, _ weight: Weight = .regular, relativeTo style: Font.TextStyle = .body)
        -> Font
    {
        .custom(weight.rawValue, size: size, relativeTo: style)
    }

    static let body = font(16)
    static let bodyBold = font(16, .bold)
    /// Folded rows, footers and badges (the desktop's 12 px).
    static let small = font(14, relativeTo: .subheadline)
    static let smallMedium = font(14, .medium, relativeTo: .subheadline)
    static let smallBold = font(14, .bold, relativeTo: .subheadline)
    static let caption = font(12.5, relativeTo: .caption)
    static let captionMedium = font(12.5, .medium, relativeTo: .caption)

    /// Code: the desktop's JetBrains Mono falls back to Menlo when it isn't
    /// installed, as it isn't bundled; Menlo is the phone's too.
    static func mono(_ size: CGFloat = 13.5) -> Font {
        .custom("Menlo-Regular", size: size, relativeTo: .footnote)
    }

    /// Registers Inter's faces for this process (they're in the app's
    /// `Fonts` folder), and gives UIKit's bars the same type.
    @MainActor static func install() {
        Device.install()
        if let urls = Bundle.main.urls(forResourcesWithExtension: "ttf", subdirectory: "Fonts") {
            CTFontManagerRegisterFontURLs(urls as CFArray, .process, true, nil)
        }
        let title = UIFontMetrics(forTextStyle: .headline)
            .scaledFont(for: UIFont(name: Weight.bold.rawValue, size: 17) ?? .boldSystemFont(ofSize: 17))
        let large = UIFontMetrics(forTextStyle: .largeTitle)
            .scaledFont(for: UIFont(name: Weight.bold.rawValue, size: 32) ?? .boldSystemFont(ofSize: 32))
        let bar = UINavigationBar.appearance()
        bar.titleTextAttributes = [.font: title, .foregroundColor: UIColor(named: "text") ?? .label]
        bar.largeTitleTextAttributes = [.font: large, .foregroundColor: UIColor(named: "text") ?? .label]
    }
}

/// iOS's shapes, where the desktop has its own: the colours, type and icons
/// are OxIDE's, the rounding and padding the phone's. A shape inside another
/// is concentric with it: its radius is the outer one's less the padding
/// between them.
enum OxideShape {
    /// A card, as rounded as a section of an inset grouped list.
    static let card: CGFloat = 26
    /// A card's padding round its text: a list row's at the sides.
    static let cardPadding = EdgeInsets(top: 16, leading: 20, bottom: 16, trailing: 20)
    /// A card's padding round boxes in it (a question's options).
    static let boxPadding: CGFloat = 12
    /// A box in a card, at `boxPadding` from its edge.
    static let box: CGFloat = card - boxPadding
    /// A list row's padding round its content, as the system's.
    static let rowPadding = EdgeInsets(top: 15, leading: 20, bottom: 15, trailing: 20)
    /// The room round the button a swiped row shows.
    static let actionPadding: CGFloat = 6
    /// A table's cell's padding round its text.
    static let cellPadding = EdgeInsets(top: 8, leading: 12, bottom: 8, trailing: 12)
    /// A block of its own in the transcript: code, a diff, a table.
    static let block: CGFloat = 14
    /// A message's bubble, as Messages': a line of text makes a capsule.
    /// The pictures above it are as rounded.
    static let bubble: CGFloat = 20
    /// A round control's side: iOS's least tap target.
    static let control: CGFloat = 44
    /// Controls floating over the whole screen (the gallery's), from its
    /// sides.
    static let screenPadding: CGFloat = 16
    /// The gap between the gallery's pictures as they slide, as Photos'.
    static let pageGap: CGFloat = 20

    static func rect(_ radius: CGFloat) -> RoundedRectangle {
        RoundedRectangle(cornerRadius: radius, style: .continuous)
    }
}

extension View {
    /// A card's surface: one container, as rounded as the system's, with its
    /// edge on it (the accent when it asks for an answer).
    func oxideCard(fill: Color = Oxide.card, edge: Color = Oxide.borderStrong) -> some View {
        let shape = OxideShape.rect(OxideShape.card)
        return self
            .background(fill, in: shape)
            .overlay(shape.strokeBorder(edge, lineWidth: 1))
    }
}

/// An icon from the desktop at a size, as its rows draw them.
struct OxideIcon: View {
    let name: String
    var size: CGFloat = 16

    init(_ name: String, size: CGFloat = 16) {
        self.name = name
        self.size = size
    }

    var body: some View {
        Image(name)
            .resizable()
            .interpolation(.high)
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

extension View {
    /// The desktop's type, colours and tint, for a SwiftUI tree; UIKit-hosted
    /// content (the chat's rows) sets them again, as it doesn't inherit them.
    func oxideStyle() -> some View {
        self
            .font(Oxide.body)
            .foregroundStyle(Oxide.text)
            .tint(Oxide.checked)
    }
}
