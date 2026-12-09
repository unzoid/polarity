import XCTest

final class PolaritySmokeUITests: XCTestCase {
    override func setUpWithError() throws {
        continueAfterFailure = false
    }

    @MainActor
    private func launchApp() -> XCUIApplication {
        let app = XCUIApplication()
        app.launch()
        return app
    }

    @MainActor
    private func tapTab(_ title: String, in app: XCUIApplication) -> Bool {
        let tabButton = app.tabBars.buttons[title]
        if tabButton.waitForExistence(timeout: 6) {
            tabButton.tap()
            return true
        }
        // Fallback for iPadOS / iOS 18 sidebar-adaptable tab bar layouts.
        let button = app.buttons[title].firstMatch
        if button.waitForExistence(timeout: 4) {
            button.tap()
            return true
        }
        return false
    }

    @MainActor
    private func settingsRow(identifier: String, prefix: String, in app: XCUIApplication) -> XCUIElement {
        let byId = app.buttons[identifier].firstMatch
        if byId.exists { return byId }
        let byCell = app.cells[identifier].firstMatch
        if byCell.exists { return byCell }
        let pred = NSPredicate(format: "label BEGINSWITH %@", prefix)
        return app.buttons.matching(pred).firstMatch
    }

    @MainActor
    private func scrollToSettingsRow(identifier: String, prefix: String, in app: XCUIApplication) -> XCUIElement {
        var row = settingsRow(identifier: identifier, prefix: prefix, in: app)
        for _ in 0..<3 {
            if row.exists && row.isHittable {
                return row
            }
            app.swipeUp()
            row = settingsRow(identifier: identifier, prefix: prefix, in: app)
        }
        return row
    }

    @MainActor
    private func assertDiscoverVisible(in app: XCUIApplication) {
        // Compact phone Discover uses DiscoverCollapsingHeader (hidden nav bar, matching AnimeHubView);
        // regular-width iPad keeps the navigation bar visible.
        XCTAssertTrue(
            app.staticTexts["Discover"].firstMatch.waitForExistence(timeout: 6)
                || app.navigationBars["Discover"].waitForExistence(timeout: 4)
        )
        XCTAssertTrue(app.buttons["Movies"].firstMatch.waitForExistence(timeout: 6))
        XCTAssertTrue(app.buttons["Shows"].firstMatch.waitForExistence(timeout: 6))
    }

    @MainActor
    func testAppShellLaunchesWithTabsAndSettings() {
        let app = launchApp()

        let settingsButton = app.buttons["nav.settings"]
        XCTAssertTrue(settingsButton.waitForExistence(timeout: 10))
        XCTAssertTrue(app.tabBars.firstMatch.waitForExistence(timeout: 5) || app.buttons["Discover"].exists)
    }

    @MainActor
    func testNavigateAcrossAllMainTabs() {
        let app = launchApp()
        XCTAssertTrue(app.buttons["nav.settings"].waitForExistence(timeout: 10))

        XCTAssertTrue(tapTab("Discover", in: app))
        assertDiscoverVisible(in: app)

        XCTAssertTrue(tapTab("Anime", in: app))
        // AnimeHubView uses PolarCollapsingBrowseHeader (hidden nav bar) with quick pills.
        XCTAssertTrue(
            app.buttons["Weekly Schedule"].firstMatch.waitForExistence(timeout: 6)
                || app.buttons["Browse & Filter"].firstMatch.waitForExistence(timeout: 6)
        )

        XCTAssertTrue(tapTab("Library", in: app))
        XCTAssertTrue(app.navigationBars["Library"].waitForExistence(timeout: 6))

        XCTAssertTrue(tapTab("Search", in: app))
        XCTAssertTrue(app.navigationBars["Search"].waitForExistence(timeout: 6))

        XCTAssertTrue(tapTab("Home", in: app))
        XCTAssertTrue(app.buttons["nav.settings"].waitForExistence(timeout: 6))
    }

    @MainActor
    func testDiscoverFiltersSwitchType() {
        let app = launchApp()
        XCTAssertTrue(app.buttons["nav.settings"].waitForExistence(timeout: 10))

        XCTAssertTrue(tapTab("Discover", in: app))
        assertDiscoverVisible(in: app)

        let moviesChip = app.buttons["Movies"].firstMatch
        let showsChip = app.buttons["Shows"].firstMatch
        showsChip.tap()
        XCTAssertTrue(app.buttons["Shows"].firstMatch.waitForExistence(timeout: 5))
        moviesChip.tap()
    }

    @MainActor
    func testAnimeHubQuickNavigation() {
        let app = launchApp()
        XCTAssertTrue(app.buttons["nav.settings"].waitForExistence(timeout: 10))

        XCTAssertTrue(tapTab("Anime", in: app))
        let browseButton = app.buttons["Browse & Filter"].firstMatch
        let scheduleButton = app.buttons["Weekly Schedule"].firstMatch
        XCTAssertTrue(browseButton.waitForExistence(timeout: 6) || scheduleButton.waitForExistence(timeout: 6))

        if browseButton.exists {
            browseButton.tap()
            let backButton = app.navigationBars.buttons.element(boundBy: 0)
            XCTAssertTrue(backButton.waitForExistence(timeout: 6))
            backButton.tap()
        }
    }

    @MainActor
    func testLibrarySectionPillsCycleCleanly() {
        let app = launchApp()
        XCTAssertTrue(app.buttons["nav.settings"].waitForExistence(timeout: 10))

        XCTAssertTrue(tapTab("Library", in: app))
        XCTAssertTrue(app.navigationBars["Library"].waitForExistence(timeout: 6))

        XCTAssertTrue(app.buttons["My List"].firstMatch.waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Watched"].firstMatch.waitForExistence(timeout: 5))

        for section in ["My List", "Watching", "Watched", "Playlists", "Downloads", "Local Files"] {
            let pill = app.buttons[section].firstMatch
            if pill.waitForExistence(timeout: 4), pill.isHittable {
                pill.tap()
            }
        }

        // Scroll the horizontal pill bar back to the leading edge before tapping "My List"
        // (ScrollViewReader auto-scrolls the strip right when "Local Files" is selected).
        let localPill = app.buttons["Local Files"].firstMatch
        if localPill.exists {
            let start = localPill.coordinate(withNormalizedOffset: CGVector(dx: 0.2, dy: 0.5))
            let end = app.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.22))
            start.press(forDuration: 0.05, thenDragTo: end)
        }

        let myListPill = app.buttons["My List"].firstMatch
        if myListPill.waitForExistence(timeout: 4), myListPill.isHittable {
            myListPill.tap()
        }
        XCTAssertTrue(app.navigationBars["Library"].exists)
    }

    @MainActor
    func testSearchIdleGenresAndQueryEntry() {
        let app = launchApp()
        XCTAssertTrue(app.buttons["nav.settings"].waitForExistence(timeout: 10))

        XCTAssertTrue(tapTab("Search", in: app))
        XCTAssertTrue(app.navigationBars["Search"].waitForExistence(timeout: 6))
        XCTAssertTrue(app.staticTexts["Genres"].waitForExistence(timeout: 6))

        // Search bar is pinned visible on open (.navigationBarDrawer(displayMode: .always)).
        let searchField = app.searchFields.firstMatch
        XCTAssertTrue(searchField.waitForExistence(timeout: 6))
        searchField.tap()
        searchField.typeText("sci fi\n")
        XCTAssertTrue(app.navigationBars["Search"].exists)
    }

    @MainActor
    func testSettingsPagesAndThemeSwitching() {
        let app = launchApp()
        let settingsButton = app.buttons["nav.settings"]
        XCTAssertTrue(settingsButton.waitForExistence(timeout: 10))
        settingsButton.tap()

        let appSettingsRow = app.buttons["profiles.appSettings"].firstMatch
        if appSettingsRow.waitForExistence(timeout: 5) {
            appSettingsRow.tap()
        }

        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 6))

        // Add-ons page: verify no bundled stream add-ons & neutral "Add-on URL" field.
        let addonsRow = settingsRow(identifier: "settings.addons", prefix: "Add-ons", in: app)
        if addonsRow.waitForExistence(timeout: 5) {
            addonsRow.tap()
            XCTAssertTrue(app.navigationBars["Add-ons"].waitForExistence(timeout: 5))
            let urlField = app.textFields["addons.urlField"].firstMatch
            XCTAssertTrue(
                urlField.waitForExistence(timeout: 5)
                    || app.textFields["Add-on URL"].firstMatch.waitForExistence(timeout: 3)
            )
            if urlField.exists, let placeholder = urlField.placeholderValue, !placeholder.isEmpty {
                XCTAssertEqual(placeholder, "Add-on URL")
            }
            app.navigationBars.buttons.element(boundBy: 0).tap()
        }

        // Appearance page: exercise Dark -> Light -> Dark theme switching.
        let appearanceRow = scrollToSettingsRow(identifier: "settings.appearance", prefix: "Appearance", in: app)
        if appearanceRow.waitForExistence(timeout: 5) {
            appearanceRow.tap()
            XCTAssertTrue(app.navigationBars["Appearance"].waitForExistence(timeout: 5))

            let lightSegment = app.buttons["Light"].firstMatch
            let darkSegment = app.buttons["Dark"].firstMatch
            if lightSegment.waitForExistence(timeout: 4) && darkSegment.exists {
                lightSegment.tap()
                darkSegment.tap()
            }
            app.navigationBars.buttons.element(boundBy: 0).tap()
        }

        // About & Credits page: verify open-source notices page opens.
        let aboutRow = scrollToSettingsRow(identifier: "settings.about", prefix: "About & Credits", in: app)
        if aboutRow.waitForExistence(timeout: 5) {
            aboutRow.tap()
            XCTAssertTrue(app.navigationBars["About & Credits"].waitForExistence(timeout: 5))
            XCTAssertTrue(app.navigationBars.buttons.element(boundBy: 0).waitForExistence(timeout: 5))
            app.navigationBars.buttons.element(boundBy: 0).tap()
        }

        let doneButton = app.buttons["Done"].firstMatch
        XCTAssertTrue(doneButton.waitForExistence(timeout: 5))
        doneButton.tap()
        XCTAssertTrue(settingsButton.waitForExistence(timeout: 6))
    }

    @MainActor
    func testWatchPartySheetOpensFromSettings() {
        let app = launchApp()
        let settingsButton = app.buttons["nav.settings"]
        XCTAssertTrue(settingsButton.waitForExistence(timeout: 10))
        settingsButton.tap()

        let appSettingsRow = app.buttons["profiles.appSettings"].firstMatch
        if appSettingsRow.waitForExistence(timeout: 5) {
            appSettingsRow.tap()
        }

        XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 6))
        let partyRow = scrollToSettingsRow(identifier: "settings.watchParty", prefix: "Watch Party", in: app)
        XCTAssertTrue(partyRow.waitForExistence(timeout: 5))
        partyRow.tap()

        XCTAssertTrue(app.navigationBars["Watch Party"].waitForExistence(timeout: 8))
        if app.staticTexts["Sign In to Use Watch Party"].waitForExistence(timeout: 3) {
            XCTAssertTrue(app.buttons["Sign In"].firstMatch.waitForExistence(timeout: 3))
        }
        let closeBtn = app.buttons["Done"].firstMatch
        if closeBtn.exists {
            closeBtn.tap()
        } else {
            app.swipeDown()
        }
    }
}
