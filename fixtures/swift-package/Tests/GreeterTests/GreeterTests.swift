import Testing
@testable import Greeter

@Suite struct GreeterTests {
    @Test func polite() {
        #expect(Greeter().greet("Ann") == "Hello, Ann.")
    }

    @Test("Casual greetings end with !")
    func casual() {
        #expect(Greeter(polite: false).greet("Bo").hasSuffix("!"))
    }
}
