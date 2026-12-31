// A file an agent opened in the Mac's editor for the user to see: its text
// as it was then, to read, at the line it was opened at. It's kept in
// memory while the Mac lists it, never stored.

import SwiftUI

extension OpenedFile: Identifiable {
    /// "main.x:12".
    var name: String {
        let file = path.split(separator: "/").last.map(String.init) ?? path
        return line.map { "\(file):\($0)" } ?? file
    }
}

/// One in the session list.
struct OpenedFileRow: View {
    let file: OpenedFile

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            OxideIcon("docRead", size: 18).padding(.top, 2)
            VStack(alignment: .leading, spacing: 3) {
                Text(file.name).font(Oxide.body).foregroundStyle(Oxide.text).lineLimit(1)
                Text("\(file.projectName) · \(file.path)")
                    .font(Oxide.small).foregroundStyle(Oxide.textSecondary)
                    .lineLimit(1).truncationMode(.middle)
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 4)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}

struct OpenedFileView: View {
    let file: OpenedFile
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase

    var body: some View {
        NavigationStack {
            Group {
                if let held = app.fileTexts[file.id] {
                    if let text = held.text {
                        Lines(text: text, first: Int(held.firstLine), at: file.line.map(Int.init), cut: held.truncated)
                    } else {
                        note("This file isn't text. You can see it on your Mac.")
                    }
                } else if !app.canAct {
                    note("Your Mac can't be reached right now.")
                } else if app.files.contains(where: { $0.id == file.id }) {
                    ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    note("Your Mac no longer offers this file.")
                }
            }
            .background(Oxide.background.ignoresSafeArea())
            .navigationTitle(file.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .oxideStyle()
        // Room to read on an iPad, where a sheet is a small form.
        .presentationSizing(.page)
        // The app's own cover is under this sheet.
        .overlay {
            if phase != .active { PrivacyCover() }
        }
        .onAppear { app.readFile(file.id) }
    }

    private func note(_ text: String) -> some View {
        Note(text: text).padding(24).frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Numbered lines, wrapped, the one it was opened at marked and in view.
private struct Lines: View {
    let lines: [Substring]
    let first: Int
    let at: Int?
    let cut: Bool

    init(text: String, first: Int, at: Int?, cut: Bool) {
        // A line break at the end isn't one more line.
        var lines = text.split(omittingEmptySubsequences: false) { $0.isNewline }
        if lines.count > 1, lines.last?.isEmpty == true { lines.removeLast() }
        self.lines = lines
        self.first = first
        self.at = at
        self.cut = cut
    }

    var body: some View {
        let digits = String(first + lines.count - 1).count
        ScrollViewReader { scroll in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if cut && first > 1 { part }
                    ForEach(lines.indices, id: \.self) { i in
                        row(i, digits: digits).id(i)
                    }
                    if cut { part }
                }
                .padding(.vertical, 8)
            }
            .onAppear {
                guard let at, lines.indices.contains(at - first) else { return }
                scroll.scrollTo(at - first, anchor: .center)
            }
        }
    }

    private var part: some View {
        Note(text: "Only part of this long file is shown.").padding(.horizontal, 12).padding(.vertical, 6)
    }

    private func row(_ i: Int, digits: Int) -> some View {
        let n = first + i
        return HStack(alignment: .firstTextBaseline, spacing: 10) {
            // Its room is the widest number's.
            Text(String(repeating: "0", count: digits)).hidden()
                .overlay(alignment: .trailing) { Text(String(n)).fixedSize() }
                .foregroundStyle(Oxide.textSubtle)
                .accessibilityHidden(true)
            Text(lines[i].isEmpty ? " " : String(lines[i]))
                .foregroundStyle(Oxide.text)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .font(Oxide.mono(12.5))
        .padding(.horizontal, 12).padding(.vertical, 1)
        .background(n == at ? Oxide.fillStrong : .clear)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Line \(n): \(String(lines[i]))")
    }
}
