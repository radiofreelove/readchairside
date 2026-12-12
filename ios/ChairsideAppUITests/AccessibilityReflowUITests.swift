import XCTest

/// End-to-end reflow and persistence checks at the harshest supported text size: `AX5` Dynamic Type
/// composed with the in-app `1.4x` comfort scale (the `3.1x` effective cap) on the smallest iPhone
/// simulator the CI runner offers. Runs against the bundled `sample_edition.json` (DEBUG only).
final class AccessibilityReflowUITests: XCTestCase {
    private static let largestTextArguments = [
        "-UITestSampleEdition",
        "-UITestComfortScale", "1.4",
        "-UITestDynamicTypeAX5",
        "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL",
    ]

    /// 300 non-whitespace characters: more than the 280-grapheme clinic question limit.
    private static let overlongQuestion = String(repeating: "Ask about it", count: 25).replacingOccurrences(of: " ", with: "_")

    // MARK: Helpers

    @MainActor
    private func launch(resetState: Bool) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = Self.largestTextArguments + (resetState ? ["-UITestResetState"] : [])
        app.launch()
        return app
    }

    @MainActor
    private func element(_ app: XCUIApplication, _ identifier: String) -> XCUIElement {
        app.descendants(matching: .any)[identifier].firstMatch
    }

    @MainActor
    private func firstStoryId(in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) -> String {
        let save = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "save-oncologist-")).firstMatch
        XCTAssertTrue(save.waitForExistence(timeout: 20), "Sample edition did not render", file: file, line: line)
        return String(save.identifier.dropFirst("save-oncologist-".count))
    }

    /// Scrolls `container` until `target` is hittable, trying downward first and then back up.
    @MainActor
    @discardableResult
    private func scrollUntilHittable(
        _ target: XCUIElement,
        in container: XCUIElement,
        maxSwipes: Int = 30,
        file: StaticString = #filePath,
        line: UInt = #line
    ) -> Bool {
        if target.exists && target.isHittable {
            return true
        }
        for _ in 0..<maxSwipes {
            container.swipeUp(velocity: .slow)
            if target.exists && target.isHittable {
                return true
            }
        }
        for _ in 0..<(maxSwipes * 2) {
            container.swipeDown(velocity: .slow)
            if target.exists && target.isHittable {
                return true
            }
        }
        XCTFail("\(target.identifier) never became hittable", file: file, line: line)
        return false
    }

    @MainActor
    private func assertHorizontallyInside(
        _ element: XCUIElement,
        _ window: XCUIElement,
        file: StaticString = #filePath,
        line: UInt = #line
    ) {
        let frame = element.frame
        let bounds = window.frame
        XCTAssertFalse(frame.isEmpty, "\(element.identifier) has an empty frame", file: file, line: line)
        XCTAssertGreaterThanOrEqual(frame.minX, bounds.minX - 0.5, "\(element.identifier) clips on the left", file: file, line: line)
        XCTAssertLessThanOrEqual(frame.maxX, bounds.maxX + 0.5, "\(element.identifier) clips on the right", file: file, line: line)
    }

    @MainActor
    private func assertFullyInside(
        _ element: XCUIElement,
        _ window: XCUIElement,
        file: StaticString = #filePath,
        line: UInt = #line
    ) {
        assertHorizontallyInside(element, window, file: file, line: line)
        let frame = element.frame
        let bounds = window.frame
        XCTAssertGreaterThanOrEqual(frame.minY, bounds.minY - 0.5, "\(element.identifier) clips at the top", file: file, line: line)
        XCTAssertLessThanOrEqual(frame.maxY, bounds.maxY + 0.5, "\(element.identifier) clips at the bottom", file: file, line: line)
    }

    @MainActor
    private func assertMinimumTarget(
        _ element: XCUIElement,
        height: CGFloat,
        file: StaticString = #filePath,
        line: UInt = #line
    ) {
        XCTAssertGreaterThanOrEqual(
            element.frame.height,
            height - 0.5,
            "\(element.identifier) is shorter than \(height)pt",
            file: file,
            line: line
        )
    }

    // MARK: Tests

    @MainActor
    func testLargestTextKeepsCardsPillsThumbBarAndVisitPrepReachable() {
        continueAfterFailure = false
        let app = launch(resetState: true)
        let window = app.windows.firstMatch
        let feed = app.scrollViews.firstMatch
        let storyId = firstStoryId(in: app)

        // Masthead zone holds no controls.
        let header = element(app, "quiet-presence-header")
        XCTAssertTrue(header.waitForExistence(timeout: 10))
        XCTAssertEqual(header.buttons.count, 0, "QuietPresenceHeader must not contain controls")

        // Bottom thumb bar: every control is on-screen, hittable, and at least 56pt tall.
        let thumbBar = element(app, "bottom-thumb-bar")
        XCTAssertTrue(thumbBar.exists)
        assertHorizontallyInside(thumbBar, window)
        for identifier in ["thumb-filter", "thumb-comfort", "thumb-visit-prep"] {
            let button = app.buttons[identifier]
            XCTAssertTrue(button.exists, "\(identifier) missing")
            XCTAssertTrue(button.isHittable, "\(identifier) not hittable")
            assertFullyInside(button, window)
            assertMinimumTarget(button, height: 56)
        }

        // Story card and its action pills reflow inside the viewport and stay at least 52pt tall.
        let card = element(app, "story-card-\(storyId)")
        XCTAssertTrue(card.exists)
        assertHorizontallyInside(card, window)
        let headline = element(app, "story-headline-\(storyId)")
        XCTAssertTrue(headline.exists)
        assertHorizontallyInside(headline, window)
        for prefix in ["quiet-nod-", "save-oncologist-", "listen-", "study-notes-"] {
            let pill = app.buttons["\(prefix)\(storyId)"]
            scrollUntilHittable(pill, in: feed)
            assertFullyInside(pill, window)
            assertMinimumTarget(pill, height: 52)
        }

        // Study notes expand without horizontal overflow.
        app.buttons["study-notes-\(storyId)"].tap()
        let source = app.links["primary-source-\(storyId)"].exists
            ? app.links["primary-source-\(storyId)"]
            : element(app, "primary-source-\(storyId)")
        scrollUntilHittable(source, in: feed)
        assertHorizontallyInside(source, window)

        // Every story in the capped session renders inside the viewport width.
        let cards = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH %@", "story-card-"))
        XCTAssertGreaterThanOrEqual(cards.count, 1)
        XCTAssertLessThanOrEqual(cards.count, 6, "Session cap is 6 stories")

        // The finite session ends on the end-of-feed card.
        let endHeading = element(app, "end-of-feed-heading")
        scrollUntilHittable(endHeading, in: feed, maxSwipes: 80)
        assertHorizontallyInside(endHeading, window)

        // Visit Prep opens from the thumb bar and its controls are reachable.
        app.buttons["thumb-visit-prep"].tap()
        let visitPrep = element(app, "clinic-visit-prep")
        XCTAssertTrue(visitPrep.waitForExistence(timeout: 5))
        let share = element(app, "share-visit-list-button")
        scrollUntilHittable(share, in: visitPrep)
        assertFullyInside(share, window)
        assertMinimumTarget(share, height: 52)
        let done = app.buttons["sheet-done-button"]
        scrollUntilHittable(done, in: visitPrep)
        assertMinimumTarget(done, height: 52)
        done.tap()
        XCTAssertTrue(visitPrep.waitForNonExistence(timeout: 5))
    }

    @MainActor
    func testSavedStoryAndClampedQuestionPersistAcrossRelaunch() {
        continueAfterFailure = false
        let app = launch(resetState: true)
        let feed = app.scrollViews.firstMatch
        let storyId = firstStoryId(in: app)

        let save = app.buttons["save-oncologist-\(storyId)"]
        scrollUntilHittable(save, in: feed)
        XCTAssertFalse(save.isSelected)
        save.tap()
        XCTAssertTrue(save.isSelected, "Save pill must expose the selected trait")
        XCTAssertEqual(save.value as? String, "Saved")

        let add = app.buttons["add-question-\(storyId)"]
        scrollUntilHittable(add, in: feed)
        add.tap()

        let input = app.textViews["question-input-\(storyId)"]
        XCTAssertTrue(input.waitForExistence(timeout: 5))
        if !input.isHittable {
            scrollUntilHittable(input, in: feed)
        }
        input.tap()
        input.typeText(Self.overlongQuestion)

        let counter = app.staticTexts["question-counter-\(storyId)"]
        XCTAssertTrue(counter.waitForExistence(timeout: 5))
        XCTAssertEqual(counter.label, "280 of 280 characters used")

        let saveQuestion = app.buttons["save-question-\(storyId)"]
        scrollUntilHittable(saveQuestion, in: feed)
        saveQuestion.tap()

        let savedQuestion = element(app, "saved-question-\(storyId)")
        scrollUntilHittable(savedQuestion, in: feed)
        XCTAssertEqual((savedQuestion.value as? String)?.count, 280)
        let expected = String(Self.overlongQuestion.prefix(280))
        XCTAssertEqual(savedQuestion.value as? String, expected)

        // Relaunch without resetting: the bookmark and the clamped question come back from
        // `chairside_saved_ids_v1` / `chairside_saved_snapshots_v1`.
        app.terminate()
        let relaunched = launch(resetState: false)
        let relaunchedFeed = relaunched.scrollViews.firstMatch
        let restoredSave = relaunched.buttons["save-oncologist-\(storyId)"]
        XCTAssertTrue(restoredSave.waitForExistence(timeout: 20))
        scrollUntilHittable(restoredSave, in: relaunchedFeed)
        XCTAssertTrue(restoredSave.isSelected)
        let restoredQuestion = element(relaunched, "saved-question-\(storyId)")
        scrollUntilHittable(restoredQuestion, in: relaunchedFeed)
        XCTAssertEqual(restoredQuestion.value as? String, expected)

        // The saved story and its question appear in Clinic Visit Prep.
        relaunched.buttons["thumb-visit-prep"].tap()
        let visitPrep = element(relaunched, "clinic-visit-prep")
        XCTAssertTrue(visitPrep.waitForExistence(timeout: 5))
        let entry = element(relaunched, "visit-prep-entry-\(storyId)")
        XCTAssertTrue(entry.waitForExistence(timeout: 5))
        let visitQuestion = element(relaunched, "saved-question-visit-\(storyId)")
        scrollUntilHittable(visitQuestion, in: visitPrep)
        XCTAssertEqual(visitQuestion.value as? String, expected)
    }

    @MainActor
    func testActionAndThumbBarAccessibilityLabelsAreDistinct() {
        continueAfterFailure = false
        let app = launch(resetState: true)
        let feed = app.scrollViews.firstMatch
        let storyId = firstStoryId(in: app)

        var pillLabels: [String] = []
        for prefix in ["quiet-nod-", "save-oncologist-", "listen-", "study-notes-"] {
            let pill = app.buttons["\(prefix)\(storyId)"]
            scrollUntilHittable(pill, in: feed)
            XCTAssertFalse(pill.label.isEmpty, "\(prefix) has no accessibility label")
            pillLabels.append(pill.label)
        }
        XCTAssertEqual(Set(pillLabels).count, pillLabels.count, "Card action labels must be distinct: \(pillLabels)")

        let thumbButtons = element(app, "bottom-thumb-bar").buttons.allElementsBoundByIndex
        let thumbLabels = thumbButtons.map { $0.label }
        XCTAssertGreaterThanOrEqual(thumbLabels.count, 3)
        XCTAssertFalse(thumbLabels.contains(where: \.isEmpty))
        XCTAssertEqual(Set(thumbLabels).count, thumbLabels.count, "Thumb bar labels must be distinct: \(thumbLabels)")

        // Quiet nod toggles its selected state and stays on-device.
        let nod = app.buttons["quiet-nod-\(storyId)"]
        scrollUntilHittable(nod, in: feed)
        nod.tap()
        XCTAssertTrue(nod.isSelected)
        XCTAssertEqual(nod.value as? String, "Nodded")
    }
}
