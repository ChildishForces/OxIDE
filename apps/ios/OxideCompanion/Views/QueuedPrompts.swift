// The prompts waiting for the agent to be done, over the composer as over
// the desktop's: a line each, the next first, with what can be done about
// it (D-1797977746).

import SwiftUI

struct QueuedPrompts: View {
    let ref: SessionRef
    /// The one being edited in the composer.
    let editing: UInt64?
    let edit: (QueuedPrompt) -> Void
    @Environment(AppModel.self) private var app
    /// Shown whole, not only their first line.
    @State private var expanded: Set<UInt64> = []
    @State private var height: CGFloat = 0
    /// About three and a half lines, so that a longer queue shows it scrolls.
    @ScaledMetric(relativeTo: .subheadline) private var most: CGFloat = 154

    var body: some View {
        if let queue = app.queues[ref], !queue.prompts.isEmpty {
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(queue.prompts, id: \.id) { row($0) }
                    if queue.more > 0 {
                        Text("and \(queue.more) more")
                            .font(Oxide.caption).foregroundStyle(Oxide.textGrey)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.leading, 40).padding(.bottom, 10)
                    }
                }
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
            }
            // The composer is measured at its content's own height, which a
            // scroll view alone doesn't limit.
            .frame(height: min(height, most))
            .scrollBounceBehavior(.basedOnSize)
            .clipShape(OxideShape.rect(22))
            .glassEffect(.regular, in: .rect(cornerRadius: 22))
            #if DEBUG && targetEnvironment(simulator)
            .onAppear { DebugLaunch.queueActIfAsked(app, ref: ref, edit: edit) }
            #endif
        }
    }

    private func row(_ q: QueuedPrompt) -> some View {
        let whole = expanded.contains(q.id)
        return HStack(alignment: .top, spacing: 8) {
            Button {
                if whole { expanded.remove(q.id) } else { expanded.insert(q.id) }
            } label: {
                HStack(alignment: .top, spacing: 8) {
                    OxideIcon("queued").padding(.top, 1)
                    Text(whole ? q.text + (q.truncated ? "…" : "") : q.firstLine)
                        .font(Oxide.small)
                        .foregroundStyle(Oxide.text)
                        .lineLimit(whole ? nil : 1)
                        .multilineTextAlignment(.leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if q.attached > 0 {
                        Text("+\(q.attached)").font(Oxide.small).foregroundStyle(Oxide.textGrey)
                    }
                }
                .padding(.vertical, 13)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Queued: \(q.text)")
            .accessibilityValue(q.attached > 0 ? "\(q.attached) attached" : "")
            .accessibilityHint(whole ? "Shows its first line" : "Shows all of it")
            if app.scopes.prompt { menu(q) }
        }
        .padding(.leading, 16)
        .padding(.trailing, app.scopes.prompt ? 0 : 16)
        .background(editing == q.id ? Oxide.fillStrong : .clear)
    }

    private func menu(_ q: QueuedPrompt) -> some View {
        Menu {
            Button("Edit") { edit(q) }
                .disabled(q.truncated)
            if app.isWorking(ref) {
                Button {
                    app.sendQueued(q, session: ref)
                } label: {
                    Text("Send Now")
                    Text("Stops what the agent is doing")
                }
            }
            Button("Remove", role: .destructive) { app.removeQueued(q, session: ref) }
        } label: {
            Image(systemName: "ellipsis")
                .foregroundStyle(Oxide.textSecondary)
                .frame(width: OxideShape.control, height: OxideShape.control)
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .disabled(!app.canAct || app.isChanging(queued: q.id))
        .accessibilityLabel("Queued message's actions")
    }
}

extension QueuedPrompt {
    /// Its first line with something on it, as the desktop's row shows it.
    var firstLine: String {
        text.split(whereSeparator: \.isNewline)
            .lazy.map { $0.trimmingCharacters(in: .whitespaces) }
            .first { !$0.isEmpty } ?? ""
    }
}

/// Over the field while it holds a queued message's text.
struct EditingQueued: View {
    let attached: UInt32
    let cancel: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Text("Editing").font(Oxide.smallMedium)
                .fixedSize()
                .accessibilityLabel("Editing queued message")
            if attached > 0 {
                Text(attached == 1 ? "1 attachment kept" : "\(attached) attachments kept")
                    .font(Oxide.small).foregroundStyle(Oxide.textGrey)
            }
            Spacer(minLength: 0)
            Button(action: cancel) {
                OxideIcon("closeSmall")
                    .frame(width: OxideShape.control, height: 36)
                    .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Cancel editing")
        }
        .lineLimit(1)
        .padding(.leading, 16)
    }
}
