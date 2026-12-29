import XCTest

final class ShellTests: XCTestCase {
    /// The text comes from the core, so this proves that the app started, opened it and shows its answer.
    @MainActor
    func testAboutShowsTheVersionOfTheCore() {
        let app = XCUIApplication()
        app.launch()
        XCTAssertTrue(app.staticTexts["No music yet"].waitForExistence(timeout: 30))
        let about = app.staticTexts["About"]
        if !about.exists {
            // On an iPhone the sections are one level up.
            app.navigationBars.buttons.firstMatch.tap()
            // A slow simulator can lose the tap. "Search" is near the top of the list; "About" is below the
            // fold and does not exist before the swipes.
            let search = app.staticTexts["Search"]
            if !search.waitForExistence(timeout: 10) {
                app.navigationBars.buttons.firstMatch.tap()
                XCTAssertTrue(search.waitForExistence(timeout: 10))
            }
        }
        for _ in 0..<5 where !about.isHittable { app.swipeUp() }
        about.tap()
        let format = NSPredicate(format: "label BEGINSWITH %@", "Library format")
        XCTAssertTrue(app.staticTexts.matching(format).firstMatch.waitForExistence(timeout: 30))
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = "About"
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }
}
