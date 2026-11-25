import XCTest
@testable import NotesKit

final class NotesTests: XCTestCase {
    func testBullet() {
        XCTAssertEqual(NoteFormatter.bullet("a"), "• a")
    }
}
