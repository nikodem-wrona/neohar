import XCTest

@testable import NeoharKit

final class NeoharKitTests: XCTestCase {
    func testTimesWithAndWithoutFractions() {
        XCTAssertNotNil(Time.parse("2026-12-16T10:53:09Z"))
        XCTAssertNotNil(Time.parse("2026-12-16T10:53:09.123Z"))
        XCTAssertNil(Time.parse("yesterday"))
    }

    func testANumberPicksItsOption() {
        // The Rust function through the bindings: this also proves that the library links.
        XCTAssertEqual(answerText(options: ["red", "blue"], text: "2"), "blue")
        XCTAssertEqual(answerText(options: ["red", "blue"], text: "green"), "green")
    }

    func testSavedSettingsWinOverTheFile() throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "neohar-tests-\(UUID())"))
        ConnectionSettings.save(SwarmConfig(server: "ws://test:7700/app", token: "t", appId: "mac"), defaults)
        XCTAssertEqual(ConnectionSettings.load(defaults).server, "ws://test:7700/app")
        XCTAssertEqual(ConnectionSettings.load(defaults).token, "t")
    }

    func testTheLabelOfAWaitForAChild() {
        let item = TaskItem(
            node: "pi", taskId: "1", title: "t", state: .inputRequired,
            reason: "waiting_for_child", project: nil, harness: "claude",
            createdAt: "2026-12-16T10:53:09Z", updatedAt: "2026-12-16T10:53:09Z",
            statusText: nil, queued: false, ended: false)
        XCTAssertEqual(item.stateLabel, "Waits for a delegated task")
    }
}
