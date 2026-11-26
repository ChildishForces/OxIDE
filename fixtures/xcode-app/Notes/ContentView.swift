import NotesKit
import Shared
import SwiftUI

/// The notes list, with a field to add one.
struct ContentView: View {
    @State private var notes = ["Buy milk", "Call Ann"]
    @State private var draft = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(Greeting.title)
                .font(.headline)
            ForEach(notes, id: \.self) { note in
                Text(NoteFormatter.bullet(note))
            }
            Spacer()
            HStack {
                TextField("New note", text: $draft)
                Button("Add") {
                    notes.append(draft)
                    draft = ""
                }
            }
        }
        .padding()
        .frame(minWidth: 240)
    }
}

#Preview("Notes") {
    ContentView()
}
