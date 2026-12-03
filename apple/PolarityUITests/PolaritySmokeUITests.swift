import XCTest

final class PolaritySmokeUITests: XCTestCase {
    @MainActor
    func testAppShellLaunchesWithTabsAndSettings() {
        let app = XCUIApplication()
        app.launch()

        let settingsButton = app.buttons["nav.settings"]
        XCTAssertTrue(settingsButton.waitForExistence(timeout: 10))
    }
}
