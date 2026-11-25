import XCTest
@testable import Greeter

final class GreeterXCTests: XCTestCase {
    func testPolite() {
        XCTAssertEqual(Greeter().greet("Ann"), "Hello, Ann.")
    }

    func testCasual() {
        XCTAssertEqual(Greeter(polite: false).greet("Bo"), "Hi Bo!")
    }
}
