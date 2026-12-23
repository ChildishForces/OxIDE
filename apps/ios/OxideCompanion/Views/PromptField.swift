// The composer's text field: UIKit's text view, for what SwiftUI's
// `TextField` can't do on iOS 26, which is to offer Paste when the clipboard
// holds a picture or a video rather than text (D-1797983248). It grows
// with its text to `lines` lines, then scrolls inside.

import SwiftUI
import UniformTypeIdentifiers

struct PromptField: UIViewRepresentable {
    let placeholder: String
    @Binding var text: String
    @Binding var focused: Bool
    var lines: CGFloat = 6
    /// Pictures and videos pasted, one provider each. Reading them has to
    /// start before this returns, while iOS still counts it as the paste.
    /// Nil while the message can't take any.
    let pasteMedia: (([NSItemProvider]) -> Void)?

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> PromptTextView {
        let view = PromptTextView(placeholder: placeholder)
        view.delegate = context.coordinator
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        #if DEBUG && targetEnvironment(simulator)
        DebugLaunch.pasteIfAsked(into: view)
        #endif
        return view
    }

    func updateUIView(_ view: PromptTextView, context: Context) {
        let coordinator = context.coordinator
        coordinator.field = self
        view.pasteMedia = pasteMedia
        if view.text != text {
            view.text = text
            view.textChanged()
        }
        // Only a change asked for here moves the focus: one the user made
        // (a tap, the keyboard swiped away) is on its way to the binding.
        guard focused != coordinator.focused else { return }
        coordinator.focused = focused
        // Not during the update: the delegate writes the binding.
        Task { @MainActor in
            if coordinator.focused { view.becomeFirstResponder() } else { view.resignFirstResponder() }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView view: PromptTextView, context: Context)
        -> CGSize?
    {
        guard let width = proposal.width, width.isFinite, width > 0 else { return nil }
        let line = view.font?.lineHeight ?? 20
        let whole = view.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        let most = (line * lines).rounded(.up)
        view.scrolls(whole > most)
        return CGSize(width: width, height: min(max(whole, line), most).rounded(.up))
    }

    @MainActor
    final class Coordinator: NSObject, UITextViewDelegate {
        var field: PromptField
        /// The focus as last asked for or reported.
        var focused = false

        init(_ field: PromptField) { self.field = field }

        func textViewDidChange(_ view: UITextView) {
            (view as? PromptTextView)?.textChanged()
            field.text = view.text
        }

        func textViewDidBeginEditing(_ view: UITextView) { report(true) }
        func textViewDidEndEditing(_ view: UITextView) { report(false) }

        private func report(_ now: Bool) {
            focused = now
            field.focused = now
        }
    }
}

/// The text view: plain text in the app's type, a placeholder, and Paste
/// for media too.
final class PromptTextView: UITextView {
    var pasteMedia: (([NSItemProvider]) -> Void)?
    /// The clipboard (a check's own, in the simulator).
    var pasteboard = UIPasteboard.general
    private let hint = UILabel()

    init(placeholder: String) {
        super.init(frame: .zero, textContainer: nil)
        let type = UIFontMetrics(forTextStyle: .body).scaledFont(
            for: UIFont(name: Oxide.Weight.regular.rawValue, size: 16) ?? .systemFont(ofSize: 16))
        font = type
        adjustsFontForContentSizeCategory = true
        textColor = UIColor(Oxide.text)
        tintColor = UIColor(Oxide.checked)
        backgroundColor = .clear
        textContainerInset = .zero
        textContainer.lineFragmentPadding = 0
        isScrollEnabled = false
        accessibilityLabel = placeholder
        hint.text = placeholder
        hint.font = type
        hint.adjustsFontForContentSizeCategory = true
        hint.textColor = .placeholderText
        hint.isAccessibilityElement = false
        addSubview(hint)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override func layoutSubviews() {
        super.layoutSubviews()
        let height = hint.intrinsicContentSize.height
        hint.frame = CGRect(x: 0, y: 0, width: bounds.width, height: height)
    }

    /// The text changed, by typing or from outside.
    func textChanged() { hint.isHidden = !text.isEmpty }

    /// Scrolls inside once the text is taller than the field may be.
    func scrolls(_ on: Bool) {
        guard isScrollEnabled != on else { return }
        isScrollEnabled = on
        guard on else { return }
        // Once the field has its height: the caret stays in view.
        Task { @MainActor in scrollRangeToVisible(selectedRange) }
    }

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if action == #selector(paste(_:)), pasteMedia != nil, holdsMedia { return true }
        return super.canPerformAction(action, withSender: sender)
    }

    override func paste(_ sender: Any?) {
        guard let pasteMedia, holdsMedia else { return super.paste(sender) }
        pasteMedia(pasteboard.itemProviders.filter { ComposerMedia.type(of: $0) != nil })
    }

    /// Whether Paste adds media. Text wins, as on the desktop (D-285): apps
    /// that copy text with a picture of it still paste text. A link alone
    /// doesn't count: Safari copies a picture with its address. Asks only
    /// for the types, which never shows iOS's paste permission.
    private var holdsMedia: Bool {
        let types = (pasteboard.types(forItemSet: nil) ?? []).joined().compactMap { UTType($0) }
        return types.contains { $0.conforms(to: .image) || $0.conforms(to: .movie) }
            && !types.contains { $0.conforms(to: .plainText) }
    }
}
