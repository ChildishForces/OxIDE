// One transcript entry. Every text in it is untrusted (ADR 0026, T7): it's
// drawn as text, Markdown without anything loaded, and nothing in it acts
// by itself: only the user's tap on a card's button, confirmed by Face ID,
// sends anything.

import SwiftUI

struct EntryView: View {
    let entry: Entry
    let session: SessionRef

    var body: some View {
        switch entry.body {
        case .user(let text):
            HStack {
                Spacer(minLength: 40)
                Text(text)
                    .textSelection(.enabled)
                    .padding(10)
                    .background(Color.accentColor.opacity(0.15), in: RoundedRectangle(cornerRadius: 14))
            }
        case .agent(let markdown):
            MarkdownText(markdown: markdown)
        case .thought(let text):
            DisclosureGroup {
                Text(text).font(.footnote).foregroundStyle(.secondary).textSelection(.enabled)
            } label: {
                Label("Thinking", systemImage: "brain").font(.footnote).foregroundStyle(.secondary)
            }
        case .tool(let title, let status, let detail):
            ToolView(title: title, status: status, detail: detail)
        case .diff(let path, let patch, let truncated):
            DiffView(path: path, patch: patch, truncated: truncated)
        case .permission(let request, let title, let options, let answered):
            PermissionCard(
                session: session, request: request, title: title, options: options,
                answered: answered)
        case .question(let request, let title, let fields, let answered):
            QuestionCard(
                session: session, request: request, title: title, fields: fields,
                answered: answered)
        case .plan(let steps):
            PlanView(steps: steps)
        case .usage(let used, let size):
            UsageView(used: used, size: size)
        case .notice(let text):
            Text(text)
                .font(.footnote).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .center)
                .multilineTextAlignment(.center)
        }
    }
}

struct ToolView: View {
    let title: String
    let status: ToolStatus
    let detail: String?

    var body: some View {
        let label = Label {
            Text(title).font(.callout).lineLimit(3)
        } icon: {
            switch status {
            case .pending: Image(systemName: "circle").foregroundStyle(.secondary)
            case .running: ProgressView().controlSize(.small)
            case .done: Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
            case .failed: Image(systemName: "xmark.circle.fill").foregroundStyle(.red)
            }
        }
        if let detail, !detail.isEmpty {
            DisclosureGroup {
                CodeText(text: detail)
            } label: {
                label
            }
        } else {
            label
        }
    }
}

struct DiffView: View {
    let path: String
    let patch: String
    let truncated: Bool
    /// Lines drawn at most, so a huge patch can't stall the phone.
    private static let maxLines = 2000

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Label(path, systemImage: "doc.text").font(.footnote.weight(.medium))
            let lines = patch.split(separator: "\n", omittingEmptySubsequences: false)
            ScrollView(.horizontal) {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(lines.prefix(Self.maxLines).enumerated()), id: \.offset) { _, line in
                        Text(line.isEmpty ? " " : String(line))
                            .font(.system(.caption, design: .monospaced))
                            .fixedSize()
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(Self.tint(line))
                    }
                }
                .padding(6)
            }
            .background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 6))
            if truncated || lines.count > Self.maxLines {
                Text("The diff is longer than shown here; see it on your Mac.")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private static func tint(_ line: Substring) -> Color {
        if line.hasPrefix("+") && !line.hasPrefix("+++") { return .green.opacity(0.18) }
        if line.hasPrefix("-") && !line.hasPrefix("---") { return .red.opacity(0.18) }
        if line.hasPrefix("@@") { return .blue.opacity(0.12) }
        return .clear
    }
}

struct PlanView: View {
    let steps: [PlanStep]

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Label("Plan", systemImage: "list.bullet").font(.footnote.weight(.semibold))
            ForEach(Array(steps.enumerated()), id: \.offset) { _, step in
                Label {
                    Text(step.text).strikethrough(step.status == .done, color: .secondary)
                } icon: {
                    switch step.status {
                    case .pending: Image(systemName: "circle").foregroundStyle(.secondary)
                    case .inProgress: Image(systemName: "circle.lefthalf.filled").foregroundStyle(.blue)
                    case .done: Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
                    }
                }
                .font(.callout)
            }
        }
        .padding(10)
        .background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 10))
    }
}

struct UsageView: View {
    let used: UInt64
    let size: UInt64

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Context: \(Self.tokens(used)) of \(Self.tokens(size)) tokens")
                .font(.caption).foregroundStyle(.secondary)
            if size > 0 {
                ProgressView(value: min(Double(used) / Double(size), 1))
            }
        }
    }

    static func tokens(_ n: UInt64) -> String {
        n >= 1000 ? String(format: "%.1fk", Double(n) / 1000) : "\(n)"
    }
}

/// A permission card: the agent asks to run something. Each option is a
/// button; Allow Always only shows when this iPhone may use it.
struct PermissionCard: View {
    let session: SessionRef
    let request: String
    let title: String
    let options: [PermissionChoice]
    let answered: String?
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label("Permission", systemImage: "hand.raised.fill")
                .font(.footnote.weight(.semibold)).foregroundStyle(.orange)
            Text(title).font(.callout).textSelection(.enabled)
            if let answered {
                let name = options.first { $0.id == answered }?.name ?? answered
                Label("Answered: \(name)", systemImage: "checkmark")
                    .font(.footnote).foregroundStyle(.secondary)
            } else if app.isPending(request: request) {
                HStack {
                    ProgressView()
                    Text("Sending…").foregroundStyle(.secondary)
                }
            } else if !app.scopes.answer {
                Text("This iPhone isn't allowed to answer.").font(.footnote).foregroundStyle(.secondary)
            } else {
                ForEach(shown, id: \.id) { option in
                    Button {
                        app.act(
                            .answer(request: request, option: option.id), session: session,
                            request: request, label: option.name)
                    } label: {
                        Text(option.name).frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)
                    .tint(Self.tint(option.kind))
                    .disabled(!app.canAct)
                }
            }
        }
        .padding(12)
        .background(Color.orange.opacity(0.08), in: RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(.orange.opacity(0.4)))
    }

    private var shown: [PermissionChoice] {
        options.filter { $0.kind != .allowAlways || app.scopes.always }
    }

    private static func tint(_ kind: ChoiceKind) -> Color {
        switch kind {
        case .allowOnce, .allowAlways: .accentColor
        case .rejectOnce, .rejectAlways: .red
        }
    }
}

/// A question form: text fields and choices, sent as one answer, or
/// declined.
struct QuestionCard: View {
    let session: SessionRef
    let request: String
    let title: String
    let fields: [Field]
    let answered: Bool
    @Environment(AppModel.self) private var app
    @State private var texts: [String: String] = [:]
    @State private var choices: [String: Set<String>] = [:]

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label("Question", systemImage: "questionmark.bubble.fill")
                .font(.footnote.weight(.semibold)).foregroundStyle(.purple)
            Text(title).font(.callout).textSelection(.enabled)
            if answered {
                Label("Answered", systemImage: "checkmark").font(.footnote).foregroundStyle(.secondary)
            } else if app.isPending(request: request) {
                HStack {
                    ProgressView()
                    Text("Sending…").foregroundStyle(.secondary)
                }
            } else if !app.scopes.answer {
                Text("This iPhone isn't allowed to answer.").font(.footnote).foregroundStyle(.secondary)
            } else {
                ForEach(fields, id: \.id) { field in
                    fieldView(field)
                }
                HStack {
                    Button("Decline", role: .destructive) {
                        app.act(
                            .decline(request: request), session: session, request: request,
                            label: "Decline")
                    }
                    .buttonStyle(.bordered)
                    Spacer()
                    Button("Send Answer") {
                        app.act(
                            .answerQuestion(request: request, answers: answers), session: session,
                            request: request, label: "Answer")
                    }
                    .buttonStyle(.borderedProminent)
                }
                .disabled(!app.canAct)
            }
        }
        .padding(12)
        .background(Color.purple.opacity(0.08), in: RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(.purple.opacity(0.4)))
    }

    @ViewBuilder
    private func fieldView(_ field: Field) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(field.label).font(.footnote.weight(.medium))
            switch field.kind {
            case .text(let multiline):
                TextField(
                    "", text: Binding(get: { texts[field.id] ?? "" }, set: { texts[field.id] = $0 }),
                    axis: multiline ? .vertical : .horizontal
                )
                .lineLimit(multiline ? 3...8 : 1...1)
                .textFieldStyle(.roundedBorder)
            case .choice(let options, let multiple):
                ForEach(options, id: \.self) { option in
                    let on = choices[field.id, default: []].contains(option)
                    Button {
                        var set = choices[field.id, default: []]
                        if multiple {
                            if on { set.remove(option) } else { set.insert(option) }
                        } else {
                            set = [option]
                        }
                        choices[field.id] = set
                    } label: {
                        Label(
                            option,
                            systemImage: multiple
                                ? (on ? "checkmark.square.fill" : "square")
                                : (on ? "largecircle.fill.circle" : "circle"))
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private var answers: [FieldAnswer] {
        fields.map { field in
            switch field.kind {
            case .text:
                FieldAnswer(field: field.id, values: [texts[field.id] ?? ""])
            case .choice(let options, _):
                // In the order the Mac listed them.
                FieldAnswer(
                    field: field.id,
                    values: options.filter { choices[field.id, default: []].contains($0) })
            }
        }
    }
}
