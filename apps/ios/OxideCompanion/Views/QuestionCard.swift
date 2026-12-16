// An agent's question form, as the desktop's question card shows it
// (`crates/oxide-workbench/src/agents/question.rs`): each question with its
// header, its options with their descriptions and "Recommended", "Other"
// with a field for an answer of your own; Skip, or Submit once every
// question has an answer. The desktop pages through several questions with
// tabs; here they're one under another, as a phone scrolls.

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

    private var draft: QuestionDraft { app.drafts[request] ?? QuestionDraft() }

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
                }
                if app.isPending(request: request) {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text("Sending…").font(Oxide.small).foregroundStyle(Oxide.textGrey)
                    }
                } else {
                    ForEach(fields, id: \.id) { field in
                        question(field)
                    }
                    if app.scopes.answer {
                        buttons
                    } else {
                        Note(text: "This iPhone isn't allowed to answer.")
                    }
                }
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Oxide.card, in: RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Oxide.borderStrong))
        }
    }

    private var buttons: some View {
        HStack(spacing: 8) {
            Spacer()
            Button("Skip") {
                app.act(.decline(request: request), session: session, request: request, label: "Skip")
            }
            .buttonStyle(OxideButtonStyle())
            Button("Submit") {
                typing = nil
                app.act(
                    .answerQuestion(request: request, answers: fields.map(draft.answer)),
                    session: session, request: request, label: "Answer")
            }
            .buttonStyle(OxideButtonStyle(primary: true))
            .disabled(!fields.allSatisfy(draft.answers))
        }
        .disabled(!app.canAct)
    }

    private func question(_ field: Field) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if let header = field.header {
                Tag(text: header)
            }
            Text(field.label)
                .font(Oxide.bodyBold).foregroundStyle(Oxide.text)
                .textSelection(.enabled)
                .padding(.bottom, 2)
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
                            .padding(.leading, 30)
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
        .padding(.horizontal, 10).padding(.vertical, 8)
        .background(Oxide.background, in: RoundedRectangle(cornerRadius: 6))
        .overlay(
            RoundedRectangle(cornerRadius: 6)
                .stroke(typing == field.id ? Oxide.accent : Oxide.border))
        .accessibilityLabel(field.label)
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
            .padding(.horizontal, 10).padding(.vertical, 9)
            .background(Oxide.fillSubtle, in: RoundedRectangle(cornerRadius: 6))
            .overlay { if on { RoundedRectangle(cornerRadius: 6).stroke(Oxide.accent) } }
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
            .padding(.horizontal, 6).padding(.vertical, 2)
            .background(Oxide.fill, in: RoundedRectangle(cornerRadius: 4))
            .overlay(RoundedRectangle(cornerRadius: 4).stroke(Oxide.borderStrong))
    }
}
