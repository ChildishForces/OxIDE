// What OxIDE asks before it does something for an agent or an MCP client
// (run a command, build, push), as the Mac's dialog says it: who wants
// what, and all of what would be done. Its buttons answer the dialog. Some
// are only answered on the Mac (a project in Safe Mode): they say so.

import SwiftUI

struct AskCard: View {
    let ask: Ask
    /// Names its project: in the session list, where no session does.
    var showsProject = false
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 4) {
                if showsProject {
                    Text(ask.projectName).font(Oxide.caption).foregroundStyle(Oxide.textGrey)
                }
                Text(ask.title).font(Oxide.bodyBold).foregroundStyle(Oxide.text)
                Text(ask.text).font(Oxide.small).foregroundStyle(Oxide.textSecondary)
            }
            if !ask.details.isEmpty { details }
            answer
        }
        .textSelection(.enabled)
        .padding(OxideShape.cardPadding)
        .frame(maxWidth: .infinity, alignment: .leading)
        // In the list it's a section like the others, so it has their fill.
        .oxideCard(
            fill: showsProject ? Oxide.background : Oxide.card,
            edge: ask.allow == nil ? Oxide.borderStrong : Oxide.accent)
    }

    /// Everything that would be done, never shortened: what's allowed is
    /// what's read. Straight on the card, not in a box of its own.
    private var details: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(ask.details.enumerated()), id: \.offset) { _, detail in
                VStack(alignment: .leading, spacing: 2) {
                    Text(detail.label).font(Oxide.caption).foregroundStyle(Oxide.textGrey)
                    Text(detail.text).font(Oxide.mono()).foregroundStyle(Oxide.text)
                }
                .accessibilityElement(children: .combine)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private var answer: some View {
        if ask.allow == nil && ask.refuse == nil {
            EmptyView()
        } else if app.isPending(request: ask.id) {
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("Sending…").font(Oxide.small).foregroundStyle(Oxide.textGrey)
            }
        } else if !app.scopes.answer {
            Note(text: "This \(Device.name) isn't allowed to answer.")
        } else {
            HStack(spacing: 8) {
                if let allow = ask.allow { button(allow, allows: true) }
                if let refuse = ask.refuse { button(refuse, allows: false) }
            }
            .disabled(!app.canAct)
        }
    }

    private func button(_ name: String, allows: Bool) -> some View {
        Button(name) { app.answer(ask, allow: allows) }
            .buttonStyle(OxideButtonStyle(primary: allows))
    }
}
