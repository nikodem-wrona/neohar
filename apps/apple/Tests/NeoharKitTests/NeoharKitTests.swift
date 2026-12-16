// Swift Testing, not XCTest: the Xcode command line tools have Swift Testing only.
import Foundation
import Testing

@testable import NeoharKit

struct NeoharKitTests {
    @Test func timesWithAndWithoutFractions() {
        #expect(Time.parse("2026-12-16T10:53:09Z") != nil)
        #expect(Time.parse("2026-12-16T10:53:09.123Z") != nil)
        #expect(Time.parse("yesterday") == nil)
    }

    @Test func aNumberPicksItsOption() {
        // The Rust function through the bindings: this also proves that the library links.
        #expect(answerText(options: ["red", "blue"], text: "2") == "blue")
        #expect(answerText(options: ["red", "blue"], text: "green") == "green")
    }

    @Test func savedSettingsWinOverTheFile() throws {
        let defaults = try #require(UserDefaults(suiteName: "neohar-tests-\(UUID())"))
        ConnectionSettings.save(SwarmConfig(server: "ws://test:7700/app", token: "t", appId: "mac"), defaults)
        #expect(ConnectionSettings.load(defaults).server == "ws://test:7700/app")
        #expect(ConnectionSettings.load(defaults).token == "t")
    }

    @Test func theLabelOfAWaitForAChild() {
        let item = TaskItem(
            node: "pi", taskId: "1", title: "t", state: .inputRequired,
            reason: "waiting_for_child", project: nil, harness: "claude",
            createdAt: "2026-12-16T10:53:09Z", updatedAt: "2026-12-16T10:53:09Z",
            statusText: nil, queued: false, ended: false)
        #expect(item.stateLabel == "Waits for a delegated task")
    }
}
