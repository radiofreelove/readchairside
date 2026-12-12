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

    /// 300 plain letters: more than the 280-grapheme clinic question limit. Only the first letter is
    /// uppercase (matching sentence autocapitalisation) and there are no digits, symbols, or spaces,
    /// so typing never toggles the shift, number, or symbol keyboards and autocorrect never rewrites
    /// a word.
    private static let overlongQuestion = "A" + String(String(repeating: "askaboutit", count: 30).dropFirst())

    /// Room left for the status bar when a scroll container starts at the very top of the window.
    private static let statusBarAllowance: CGFloat = 44
    /// Extra distance so a tall element's edge clears the edge of the reading band.
    private static let revealMargin: CGFloat = 16
    /// How far inside the reading band an element's centre must sit to count as in reach.
    private static let centreInset: CGFloat = 8
    /// Drags shorter than this are swallowed by the scroll view's touch slop.
    private static let minimumDrag: CGFloat = 40
    /// Release speed (pixels per second) for a momentum flick toward a distant target.
    private static var flingVelocity: XCUIGestureVelocity { XCUIGestureVelocity(rawValue: 5000) }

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

    /// The vertical span of `container` that is actually visible to the reader: below the status bar,
    /// above the software keyboard, and above `obstruction` (the `BottomThumbBar` `safeAreaInset`,
    /// which floats above the keyboard and grows to three rows at `AX5 + 1.4x`).
    @MainActor
    private func visibleBand(
        in app: XCUIApplication,
        container: XCUIElement,
        avoiding obstruction: XCUIElement?
    ) -> ClosedRange<CGFloat> {
        let window = app.windows.firstMatch.frame
        var box = window
        if container.exists {
            let frame = container.frame.intersection(window)
            if !frame.isNull, !frame.isEmpty {
                box = frame
            }
        }
        var top = box.minY
        if top <= window.minY + 1 {
            top = window.minY + Self.statusBarAllowance
        }
        var bottom = box.maxY
        var covers: [XCUIElement] = [app.keyboards.firstMatch]
        if let obstruction {
            covers.append(obstruction)
        }
        for cover in covers where cover.exists {
            let frame = cover.frame
            if !frame.isEmpty, frame.minY > top {
                bottom = min(bottom, frame.minY)
            }
        }
        return top...max(top, bottom)
    }

    /// How far the content must move up (positive) or down (negative) to bring `frame` into `band`.
    /// An element is in reach once its centre (where XCUITest taps it) sits inside the band; one that
    /// is not is aimed at the band's centre, which leaves the most slack on both sides because
    /// synthesised drags never land to the point. Elements taller than the band only need to span
    /// its middle.
    private func revealDelta(for frame: CGRect, in band: ClosedRange<CGFloat>) -> CGFloat {
        let height = band.upperBound - band.lowerBound
        if frame.height <= height {
            let inset = min(Self.centreInset, height / 4)
            if frame.midY < band.lowerBound + inset || frame.midY > band.upperBound - inset {
                return frame.midY - (band.lowerBound + height / 2)
            }
            return 0
        }
        let middle = band.lowerBound + height / 2
        if frame.minY > middle {
            return frame.minY - band.lowerBound - Self.revealMargin
        }
        if frame.maxY < middle {
            return frame.maxY - band.upperBound + Self.revealMargin
        }
        return 0
    }

    /// Drags the content by `delta` points with an explicit press-drag gesture inside the visible
    /// reading band. Inside a sheet the gesture stays in the safe middle band (about 58% to 22% of the
    /// window height toward the end, 28% to 60% back) so it never touches the sheet grabber; in the
    /// feed it may use the whole band above the `BottomThumbBar`, but never starts on the bar itself.
    /// A precise drag holds before lifting, which cancels momentum, so it moves a predictable
    /// distance and can never pull-dismiss a `.sheet`. A `fling` lifts at speed to cover thousands of
    /// points of `AX5 + 1.4x` text in one gesture; callers only fling while far from the target, and
    /// never back toward the top of a sheet.
    @MainActor
    private func drag(
        _ app: XCUIApplication,
        contentBy delta: CGFloat,
        within band: ClosedRange<CGFloat>,
        inSheet: Bool,
        fling: Bool,
        file: StaticString = #filePath,
        line: UInt = #line
    ) -> Bool {
        let window = app.windows.firstMatch
        let frame = window.frame
        let upLimit = inSheet
            ? max(band.lowerBound + 12, frame.minY + frame.height * 0.22)
            : max(band.lowerBound + 12, frame.minY + frame.height * 0.10)
        let downLimit = inSheet
            ? min(band.upperBound - 12, frame.minY + frame.height * 0.60)
            : band.upperBound - 12
        guard downLimit - upLimit >= Self.minimumDrag else {
            XCTFail("Reading band \(band) is too small to scroll safely", file: file, line: line)
            return false
        }
        let distance = fling ? downLimit - upLimit : min(max(abs(delta), Self.minimumDrag), downLimit - upLimit)
        let startY: CGFloat
        let endY: CGFloat
        if delta > 0 {
            startY = inSheet ? min(downLimit, frame.minY + frame.height * 0.58) : downLimit
            endY = max(upLimit, startY - distance)
        } else {
            startY = inSheet ? max(upLimit, frame.minY + frame.height * 0.28) : upLimit
            endY = min(downLimit, startY + distance)
        }
        let origin = window.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0))
        let start = origin.withOffset(CGVector(dx: frame.width / 2, dy: startY - frame.minY))
        let end = origin.withOffset(CGVector(dx: frame.width / 2, dy: endY - frame.minY))
        if fling {
            start.press(forDuration: 0.05, thenDragTo: end, withVelocity: Self.flingVelocity, thenHoldForDuration: 0)
        } else {
            start.press(forDuration: 0.05, thenDragTo: end, withVelocity: .fast, thenHoldForDuration: 0.15)
        }
        return true
    }

    /// While `target` lies below the feed's reading band, taps the thumb bar's "Next card" control as
    /// long as that cannot jump past it by more than one reading band: each tap aligns the next card
    /// (or the end-of-feed card) with the top of the feed. Far quicker than dragging through cards of
    /// `AX5 + 1.4x` text, and it exercises the one-handed control a reader would use.
    @MainActor
    private func jumpWithThumbBar(
        toward target: XCUIElement,
        in app: XCUIApplication,
        container: XCUIElement,
        thumbBar: XCUIElement
    ) {
        let next = app.buttons["thumb-next"]
        let anchors = app.descendants(matching: .any).matching(
            NSPredicate(format: "identifier BEGINSWITH %@ OR identifier == %@", "story-card-", "end-of-feed-card")
        )
        for _ in 0..<8 {
            guard next.exists, next.label == "Next card" else {
                return
            }
            let band = visibleBand(in: app, container: container, avoiding: thumbBar)
            let frame = target.frame
            guard frame.minY > band.upperBound else {
                return
            }
            let tops = anchors.allElementsBoundByIndex.map { $0.frame.minY }
            guard let nextTop = tops.filter({ $0 > band.lowerBound + 1 }).min(),
                  nextTop <= frame.minY || nextTop - frame.maxY < band.upperBound - band.lowerBound
            else {
                return
            }
            next.tap()
        }
    }

    /// Scrolls `container` until the centre of `target` sits inside the visible reading band and the
    /// element is hittable. The direction and distance of every drag come from the target's frame
    /// (SwiftUI lays out every card in the non-lazy feed, so off-screen frames are known), so the
    /// helper never wanders.
    @MainActor
    @discardableResult
    private func scrollUntilReachable(
        _ target: XCUIElement,
        in app: XCUIApplication,
        container: XCUIElement,
        avoiding obstruction: XCUIElement? = nil,
        maxDrags: Int = 24,
        file: StaticString = #filePath,
        line: UInt = #line
    ) -> Bool {
        guard target.exists || target.waitForExistence(timeout: 5) else {
            XCTFail("Element to scroll to does not exist", file: file, line: line)
            return false
        }
        let inSheet = obstruction == nil
        if let obstruction {
            jumpWithThumbBar(toward: target, in: app, container: container, thumbBar: obstruction)
        }
        var band: ClosedRange<CGFloat> = 0...0
        var frame = CGRect.zero
        // Synthesised drags carry a little residual momentum, so precise drags request only part of
        // the remaining distance, and the gain shrinks further whenever a drag overshoots.
        var gain: CGFloat = 0.7
        var previousDelta: CGFloat = 0
        for attempt in 0...maxDrags {
            band = visibleBand(in: app, container: container, avoiding: obstruction)
            frame = target.frame
            let delta = revealDelta(for: frame, in: band)
            if delta == 0 {
                if target.isHittable {
                    return true
                }
                break
            }
            if previousDelta != 0, (previousDelta > 0) != (delta > 0) {
                gain = max(gain * 0.6, 0.25)
            }
            previousDelta = delta
            let far = abs(delta) > (band.upperBound - band.lowerBound) * 2.5
            let fling = far && (delta > 0 || !inSheet)
            let requested = fling ? delta : delta * gain
            if attempt == maxDrags
                || !drag(app, contentBy: requested, within: band, inSheet: inSheet, fling: fling, file: file, line: line) {
                break
            }
        }
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = "unreachable-\(target.identifier)"
        screenshot.lifetime = .keepAlways
        add(screenshot)
        XCTFail(
            "\(target.identifier) never became reachable: frame \(frame), visible band \(band), hittable \(target.isHittable)",
            file: file,
            line: line
        )
        return false
    }

    /// Dismisses the software keyboard with the feed's `.scrollDismissesKeyboard(.interactively)`
    /// gesture: a drag that starts on scrollable content above the floating thumb bar (and off the
    /// focused editor when possible) and ends inside the keyboard. Does nothing when no software
    /// keyboard is shown (for example with a connected hardware keyboard).
    @MainActor
    private func dismissKeyboard(
        in app: XCUIApplication,
        editor: XCUIElement,
        thumbBar: XCUIElement,
        file: StaticString = #filePath,
        line: UInt = #line
    ) {
        let keyboard = app.keyboards.firstMatch
        guard keyboard.exists else {
            return
        }
        let window = app.windows.firstMatch
        let frame = window.frame
        let origin = window.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0))
        for _ in 0..<3 {
            var ceiling = keyboard.exists ? keyboard.frame.minY : frame.maxY
            if thumbBar.exists, !thumbBar.frame.isEmpty {
                ceiling = min(ceiling, thumbBar.frame.minY)
            }
            let editorFrame = editor.exists ? editor.frame : .zero
            let firstY = frame.minY + Self.statusBarAllowance + 12
            var startY = firstY
            var candidate = firstY
            while candidate < ceiling - 12 {
                if candidate < editorFrame.minY || candidate > editorFrame.maxY {
                    startY = candidate
                    break
                }
                candidate += 16
            }
            let start = origin.withOffset(CGVector(dx: frame.width / 2, dy: startY - frame.minY))
            let end = origin.withOffset(CGVector(dx: frame.width / 2, dy: frame.height - 8))
            start.press(forDuration: 0.05, thenDragTo: end, withVelocity: .fast, thenHoldForDuration: 0)
            if keyboard.waitForNonExistence(timeout: 3) {
                return
            }
        }
        XCTFail("The software keyboard did not dismiss", file: file, line: line)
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
            scrollUntilReachable(pill, in: app, container: feed, avoiding: thumbBar)
            assertFullyInside(pill, window)
            assertMinimumTarget(pill, height: 52)
        }

        // Study notes expand (above the action row) without horizontal overflow.
        app.buttons["study-notes-\(storyId)"].tap()
        let sourceId = "primary-source-\(storyId)"
        XCTAssertTrue(element(app, sourceId).waitForExistence(timeout: 5), "Study notes did not expand")
        let source = app.buttons[sourceId].exists
            ? app.buttons[sourceId]
            : (app.links[sourceId].exists ? app.links[sourceId] : element(app, sourceId))
        scrollUntilReachable(source, in: app, container: feed, avoiding: thumbBar)
        assertHorizontallyInside(source, window)

        // Every story in the capped session renders inside the viewport width.
        let cards = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH %@", "story-card-"))
        XCTAssertGreaterThanOrEqual(cards.count, 1)
        XCTAssertLessThanOrEqual(cards.count, 6, "Session cap is 6 stories")

        // The finite session ends on the end-of-feed card, reached card by card with "Next card".
        let endHeading = element(app, "end-of-feed-heading")
        scrollUntilReachable(endHeading, in: app, container: feed, avoiding: thumbBar)
        assertHorizontallyInside(endHeading, window)

        // Visit Prep opens from the thumb bar and its controls are reachable inside the sheet.
        app.buttons["thumb-visit-prep"].tap()
        let visitPrep = element(app, "clinic-visit-prep")
        XCTAssertTrue(visitPrep.waitForExistence(timeout: 5))
        let done = app.buttons["sheet-done-button"]
        XCTAssertTrue(done.waitForExistence(timeout: 5))
        scrollUntilReachable(done, in: app, container: visitPrep)
        assertMinimumTarget(done, height: 52)
        let share = element(app, "share-visit-list-button")
        scrollUntilReachable(share, in: app, container: visitPrep)
        assertFullyInside(share, window)
        assertMinimumTarget(share, height: 52)
        scrollUntilReachable(done, in: app, container: visitPrep)
        done.tap()
        XCTAssertTrue(visitPrep.waitForNonExistence(timeout: 5))
    }

    @MainActor
    func testSavedStoryAndClampedQuestionPersistAcrossRelaunch() {
        continueAfterFailure = false
        let app = launch(resetState: true)
        let feed = app.scrollViews.firstMatch
        let thumbBar = element(app, "bottom-thumb-bar")
        let storyId = firstStoryId(in: app)

        let save = app.buttons["save-oncologist-\(storyId)"]
        scrollUntilReachable(save, in: app, container: feed, avoiding: thumbBar)
        XCTAssertFalse(save.isSelected)
        save.tap()
        XCTAssertTrue(save.isSelected, "Save pill must expose the selected trait")
        XCTAssertEqual(save.value as? String, "Saved")

        // Saving reveals the private question editor above the action row.
        let add = app.buttons["add-question-\(storyId)"]
        XCTAssertTrue(add.waitForExistence(timeout: 5))
        scrollUntilReachable(add, in: app, container: feed, avoiding: thumbBar)
        add.tap()

        // "Add question" focuses the editor programmatically; only tap it when no software keyboard
        // appeared (for example with a connected hardware keyboard), so a tap can never land on the
        // thumb bar floating above the keyboard.
        let input = app.textViews["question-input-\(storyId)"]
        XCTAssertTrue(input.waitForExistence(timeout: 5))
        if !app.keyboards.firstMatch.waitForExistence(timeout: 3) {
            scrollUntilReachable(input, in: app, container: feed, avoiding: thumbBar)
            input.tap()
        }
        input.typeText(Self.overlongQuestion)

        let counter = app.staticTexts["question-counter-\(storyId)"]
        XCTAssertTrue(counter.waitForExistence(timeout: 5))
        XCTAssertEqual(counter.label, "280 of 280 characters used")

        // At AX5 the keyboard plus the floating three-row thumb bar leave almost no reading band, so
        // dismiss the keyboard before scrolling to "Save note".
        dismissKeyboard(in: app, editor: input, thumbBar: thumbBar)
        let saveQuestion = app.buttons["save-question-\(storyId)"]
        scrollUntilReachable(saveQuestion, in: app, container: feed, avoiding: thumbBar)
        saveQuestion.tap()

        let expected = String(Self.overlongQuestion.prefix(280))
        let savedQuestion = element(app, "saved-question-\(storyId)")
        XCTAssertTrue(savedQuestion.waitForExistence(timeout: 5))
        scrollUntilReachable(savedQuestion, in: app, container: feed, avoiding: thumbBar)
        XCTAssertEqual((savedQuestion.value as? String)?.count, 280)
        XCTAssertEqual(savedQuestion.value as? String, expected)

        // Relaunch without resetting: the bookmark and the clamped question come back from
        // `chairside_saved_ids_v1` / `chairside_saved_snapshots_v1`.
        app.terminate()
        let relaunched = launch(resetState: false)
        let relaunchedFeed = relaunched.scrollViews.firstMatch
        let relaunchedThumbBar = element(relaunched, "bottom-thumb-bar")
        let restoredSave = relaunched.buttons["save-oncologist-\(storyId)"]
        XCTAssertTrue(restoredSave.waitForExistence(timeout: 20))
        scrollUntilReachable(restoredSave, in: relaunched, container: relaunchedFeed, avoiding: relaunchedThumbBar)
        XCTAssertTrue(restoredSave.isSelected)
        let restoredQuestion = element(relaunched, "saved-question-\(storyId)")
        scrollUntilReachable(restoredQuestion, in: relaunched, container: relaunchedFeed, avoiding: relaunchedThumbBar)
        XCTAssertEqual(restoredQuestion.value as? String, expected)

        // The saved story and its question appear in Clinic Visit Prep.
        relaunched.buttons["thumb-visit-prep"].tap()
        let visitPrep = element(relaunched, "clinic-visit-prep")
        XCTAssertTrue(visitPrep.waitForExistence(timeout: 5))
        let entry = element(relaunched, "visit-prep-entry-\(storyId)")
        XCTAssertTrue(entry.waitForExistence(timeout: 5))
        let visitQuestion = element(relaunched, "saved-question-visit-\(storyId)")
        scrollUntilReachable(visitQuestion, in: relaunched, container: visitPrep)
        XCTAssertEqual(visitQuestion.value as? String, expected)
    }

    @MainActor
    func testActionAndThumbBarAccessibilityLabelsAreDistinct() {
        continueAfterFailure = false
        let app = launch(resetState: true)
        let feed = app.scrollViews.firstMatch
        let thumbBar = element(app, "bottom-thumb-bar")
        let storyId = firstStoryId(in: app)

        var pillLabels: [String] = []
        for prefix in ["quiet-nod-", "save-oncologist-", "listen-", "study-notes-"] {
            let pill = app.buttons["\(prefix)\(storyId)"]
            scrollUntilReachable(pill, in: app, container: feed, avoiding: thumbBar)
            XCTAssertFalse(pill.label.isEmpty, "\(prefix) has no accessibility label")
            pillLabels.append(pill.label)
        }
        XCTAssertEqual(Set(pillLabels).count, pillLabels.count, "Card action labels must be distinct: \(pillLabels)")

        let thumbLabels = thumbBar.buttons.allElementsBoundByIndex.map { $0.label }
        XCTAssertGreaterThanOrEqual(thumbLabels.count, 3)
        XCTAssertFalse(thumbLabels.contains(where: \.isEmpty))
        XCTAssertEqual(Set(thumbLabels).count, thumbLabels.count, "Thumb bar labels must be distinct: \(thumbLabels)")

        // Quiet nod toggles its selected state and stays on-device.
        let nod = app.buttons["quiet-nod-\(storyId)"]
        scrollUntilReachable(nod, in: app, container: feed, avoiding: thumbBar)
        nod.tap()
        XCTAssertTrue(nod.isSelected)
        XCTAssertEqual(nod.value as? String, "Nodded")
    }
}
