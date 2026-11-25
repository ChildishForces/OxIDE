/// Formats notes (a group-based target: its files are listed in the
/// project, not a synchronized folder).
public enum NoteFormatter {
    public static func bullet(_ note: String) -> String {
        "• \(note)"
    }
}
