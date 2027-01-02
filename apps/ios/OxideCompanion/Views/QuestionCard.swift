// An agent's question form, as the desktop's question card shows it
// (`crates/oxide-workbench/src/agents/question.rs`): each question with its
// header, its options with their descriptions and "Recommended", "Other"
// with a field for an answer of your own; Skip, or Submit once every
// question has an answer. Several questions are steps, one shown at a time:
// the next slides in from the side while the card takes its height. The
// desktop's tabs are the bars at the top here, one for each question.

import SwiftUI

/// What's been filled in of a question's form so far. The model keeps it
/// (`AppModel.drafts`): a row's own state goes when it scrolls away.
struct QuestionDraft: Equatable {
    /// The options picked, by field.
    var picked: [String: Set<String>] = [:]
    /// The fields whose "Other" is picked.
    var other: Set<String> = []
    /// What's typed, by field: a text field's, or "Other"'s.
    var texts: [String: String] = [:]
    /// The question shown, by position.
    var step = 0

    func text(_ field: Field) -> String {
        (texts[field.id] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// Picks (or unpicks) an option: one's alone unless several may be.
    mutating func toggle(_ option: String, of field: Field, multiple: Bool) {
        if multiple {
            picked[field.id, default: []].formSymmetricDifference([option])
        } else {
            picked[field.id] = [option]
            other.remove(field.id)
        }
    }

    mutating func toggleOther(of field: Field, multiple: Bool) {
        if multiple {
            other.formSymmetricDifference([field.id])
        } else {
            other.insert(field.id)
            picked[field.id] = []
        }
    }

    /// Whether `field` has an answer the Mac will take: no "Other" left
    /// empty, a number where one's wanted.
    func answers(_ field: Field) -> Bool {
        switch field.kind {
        case .text(_, let number):
            let text = text(field)
            return !text.isEmpty && (!number || Double(text) != nil)
        case .choice:
            if other.contains(field.id) { return !text(field).isEmpty }
            return !picked[field.id, default: []].isEmpty
        }
    }

    func answer(_ field: Field) -> FieldAnswer {
        switch field.kind {
        case .text:
            return FieldAnswer(field: field.id, values: [text(field)])
        case .choice(let options, _, _):
            // In the order the Mac listed them, then your own.
            var values = options.map(\.label).filter { picked[field.id, default: []].contains($0) }
            if other.contains(field.id) { values.append(text(field)) }
            return FieldAnswer(field: field.id, values: values)
        }
    }
}

struct QuestionCard: View {
    let session: SessionRef
    let request: String
    let title: String
    let fields: [Field]
    let answered: String?
    @Environment(AppModel.self) private var app
    /// The field being typed in.
    @FocusState private var typing: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.transcriptList) private var transcriptList

    /// The card's padding, which the questions slide across.
    private static let padding = OxideShape.boxPadding
    /// How much further in its text is, level with the other cards'.
    private static let textInset = OxideShape.cardPadding.leading - OxideShape.boxPadding
    /// A question sliding in, and the card's height with it.
    static let slide = Animation.smooth(duration: 0.35)

    private var draft: QuestionDraft { app.drafts[request] ?? QuestionDraft() }

    private var step: Int { max(0, min(draft.step, fields.count - 1)) }

    /// Shows the question at `next`. The keyboard stays up only if there's
    /// something to type there too.
    private func go(to next: Int) {
        guard next != step, fields.indices.contains(next) else { return }
        if typing != nil {
            if case .text = fields[next].kind { typing = fields[next].id } else { typing = nil }
        }
        withAnimation(reduceMotion ? nil : Self.slide) { change { $0.step = next } }
    }

    private func change(_ edit: (inout QuestionDraft) -> Void) {
        edit(&app.drafts[request, default: QuestionDraft()])
    }

    var body: some View {
        if let answered {
            Note(text: "\(answered): \(title)")
        } else {
            VStack(alignment: .leading, spacing: 16) {
                // The form's title is its first question's text.
                if !fields.contains(where: { $0.label == title }) {
                    Text(title).font(Oxide.bodyBold).foregroundStyle(Oxide.text).textSelection(.enabled)
                        .padding(.horizontal, Self.textInset)
                }
                if app.isPending(request: request) {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text("Sending…").font(Oxide.small).foregroundStyle(Oxide.textGrey)
                    }
                    .padding(.horizontal, Self.textInset)
                } else {
                    if fields.count > 1 { steps.padding(.horizontal, Self.textInset) }
                    pages
                    if app.scopes.answer || fields.count > 1 { buttons }
                    if !app.scopes.answer {
                        Note(text: "This \(Device.name) isn't allowed to answer.")
                            .padding(.horizontal, Self.textInset)
                    }
                }
            }
            .padding(.horizontal, Self.padding)
            // Its first line is text, its last the buttons.
            .padding(.top, OxideShape.cardPadding.top).padding(.bottom, Self.padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .oxideCard()
        }
    }

    /// A bar for each question, the one shown and those answered colored,
    /// and which one this is. Tapping a bar goes to its question.
    private var steps: some View {
        HStack(spacing: 4) {
            ForEach(Array(fields.enumerated()), id: \.element.id) { index, field in
                let answered = draft.answers(field)
                Button { go(to: index) } label: {
                    Capsule()
                        .fill(
                            index == step
                                ? Oxide.accent : answered ? Oxide.accent.opacity(0.45) : Oxide.fillStrong)
                        .frame(height: 4)
                        .padding(.vertical, 12)
                        .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Question \(index + 1) of \(fields.count): \(field.header ?? field.label)")
                .accessibilityValue(answered ? "Answered" : "Not answered")
                .accessibilityAddTraits(index == step ? .isSelected : [])
            }
            Text("\(step + 1) / \(fields.count)")
                .font(Oxide.caption).monospacedDigit()
                .foregroundStyle(Oxide.textMuted)
                .padding(.leading, 6)
                .accessibilityHidden(true)
        }
        // The bars' room for a finger isn't space round them.
        .padding(.vertical, -10)
    }

    /// The questions side by side, the one shown in view. They slide across
    /// the card's whole width, so its padding is each question's own.
    private var pages: some View {
        StepPages(position: Double(step)) {
            ForEach(Array(fields.enumerated()), id: \.element.id) { index, field in
                question(field)
                    .padding(.horizontal, Self.padding)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    // Moves as one, not each text and box on its own.
                    .geometryGroup()
                    .allowsHitTesting(index == step)
                    .accessibilityHidden(index != step)
            }
        }
        .clipped()
        .padding(.horizontal, -Self.padding)
        .onChange(of: step) { transcriptList?.list?.followRows() }
    }

    private var buttons: some View {
        HStack(spacing: 8) {
            if app.scopes.answer {
                Button("Skip") {
                    app.act(.decline(request: request), session: session, request: request, label: "Skip")
                }
                .buttonStyle(OxideButtonStyle())
                .disabled(!app.canAct)
            }
            Spacer(minLength: 0)
            // The same buttons at every step: one taken away as the card
            // changes height would fade out where it was, outside the card.
            if fields.count > 1 {
                Button("Previous") { go(to: step - 1) }
                    .buttonStyle(OxideButtonStyle())
                    .opacity(step > 0 ? 1 : 0)
                    .disabled(step == 0)
                    .accessibilityHidden(step == 0)
            }
            let last = step == fields.count - 1
            let hidden = last && !app.scopes.answer
            Button(last ? "Submit" : "Next") {
                if last { submit() } else { go(to: step + 1) }
            }
            .buttonStyle(OxideButtonStyle(primary: true))
            .opacity(hidden ? 0 : 1)
            .disabled(hidden || last && (!app.canAct || !fields.allSatisfy(draft.answers)))
            .accessibilityHidden(hidden)
        }
    }

    private func submit() {
        typing = nil
        app.act(
            .answerQuestion(request: request, answers: fields.map(draft.answer)),
            session: session, request: request, label: "Answer")
    }

    private func question(_ field: Field) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            if let header = field.header {
                Tag(text: header).padding(.leading, Self.textInset)
            }
            Text(field.label)
                .font(Oxide.bodyBold).foregroundStyle(Oxide.text)
                .textSelection(.enabled)
                .padding(.horizontal, Self.textInset)
                .padding(.bottom, 4)
            switch field.kind {
            case .text(let multiline, let number):
                input(field, multiline: multiline, number: number)
            case .choice(let options, let multiple, let other):
                // By position: an agent may list the same label twice.
                ForEach(Array(options.enumerated()), id: \.offset) { _, option in
                    OptionRow(
                        label: option.label, description: option.description,
                        recommended: option.recommended, multiple: multiple,
                        on: draft.picked[field.id, default: []].contains(option.label)
                    ) {
                        change { $0.toggle(option.label, of: field, multiple: multiple) }
                    }
                }
                if other {
                    let on = draft.other.contains(field.id)
                    OptionRow(label: "Other", multiple: multiple, on: on) {
                        change { $0.toggleOther(of: field, multiple: multiple) }
                        typing = draft.other.contains(field.id) ? field.id : nil
                    }
                    if on {
                        input(field, multiline: true, number: false)
                    }
                }
            }
        }
        .disabled(!app.scopes.answer)
    }

    private func input(_ field: Field, multiline: Bool, number: Bool) -> some View {
        TextField(
            number ? "A number" : "Type your answer",
            text: Binding(
                get: { draft.texts[field.id] ?? "" },
                set: { text in change { $0.texts[field.id] = text } }),
            axis: multiline ? .vertical : .horizontal
        )
        .lineLimit(multiline ? 1...8 : 1...1)
        .keyboardType(number ? .numbersAndPunctuation : .default)
        .focused($typing, equals: field.id)
        .font(Oxide.body)
        .padding(.horizontal, 14).padding(.vertical, 12)
        .background(Oxide.background, in: OxideShape.rect(OxideShape.box))
        .overlay(
            OxideShape.rect(OxideShape.box)
                .strokeBorder(typing == field.id ? Oxide.accent : Oxide.border))
        .accessibilityLabel(field.label)
    }
}

/// Pages side by side, as tall as the one at `position`. Between two, they
/// are part of the way across and the height part of the way from one's to
/// the other's: one animated number moves both, and the transcript's row is
/// measured again with each frame of it.
private struct StepPages: Layout {
    var position: Double

    var animatableData: Double {
        get { position }
        set { position = newValue }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard !subviews.isEmpty else { return .zero }
        let width = proposal.width ?? subviews.map { $0.sizeThatFits(.unspecified).width }.max() ?? 0
        let at = min(max(position, 0), Double(subviews.count - 1))
        let page = ProposedViewSize(width: width, height: nil)
        let from = subviews[Int(at.rounded(.down))].sizeThatFits(page).height
        let to = subviews[Int(at.rounded(.up))].sizeThatFits(page).height
        return CGSize(width: width, height: from + (to - from) * (at - at.rounded(.down)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (index, page) in subviews.enumerated() {
            page.place(
                at: CGPoint(x: bounds.minX + (Double(index) - position) * bounds.width, y: bounds.minY),
                proposal: ProposedViewSize(width: bounds.width, height: nil))
        }
    }
}

/// An option: a radio or a check box, its label, "Recommended", and what
/// choosing it means.
private struct OptionRow: View {
    let label: String
    var description: String? = nil
    var recommended = false
    let multiple: Bool
    let on: Bool
    let tap: () -> Void

    var body: some View {
        Button(action: tap) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Image(
                    systemName: multiple
                        ? (on ? "checkmark.square.fill" : "square")
                        : (on ? "largecircle.fill.circle" : "circle")
                )
                .foregroundStyle(on ? Oxide.accent : Oxide.textSecondary)
                VStack(alignment: .leading, spacing: 3) {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 8) { name }
                        VStack(alignment: .leading, spacing: 3) { name }
                    }
                    if let description {
                        Text(description).font(Oxide.small).foregroundStyle(Oxide.textMuted)
                    }
                }
                Spacer(minLength: 0)
            }
            .font(Oxide.body)
            .multilineTextAlignment(.leading)
            .padding(.horizontal, 14).padding(.vertical, 12)
            .background(Oxide.fillSubtle, in: OxideShape.rect(OxideShape.box))
            .overlay { if on { OxideShape.rect(OxideShape.box).strokeBorder(Oxide.accent) } }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    @ViewBuilder
    private var name: some View {
        Text(label).foregroundStyle(Oxide.text)
        if recommended { Tag(text: "Recommended") }
    }
}

/// A small grey tag: a question's header, "Recommended".
private struct Tag: View {
    let text: String

    var body: some View {
        Text(text)
            .font(Oxide.caption)
            .foregroundStyle(Oxide.textMuted)
            .padding(.horizontal, 9).padding(.vertical, 3)
            .background(Oxide.fill, in: Capsule())
            .overlay(Capsule().strokeBorder(Oxide.borderStrong))
    }
}
