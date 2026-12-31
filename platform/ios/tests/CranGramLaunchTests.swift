import XCTest

@MainActor
final class CranGramLaunchTests: RobotTestCase {
    func testColdLaunchAndReturnToSignIn() {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "dev.cranpose.crangram")
        app.launch()
        let title = named("CranGram", in: app)
        XCTAssertTrue(title.waitForExistence(timeout: 60))
        let signIn = app.descendants(matching: .any).matching(NSPredicate(
            format: "label == %@ OR label BEGINSWITH %@",
            "Send Code", "Enter your Telegram developer API credentials"
        )).firstMatch
        XCTAssertTrue(signIn.waitForExistence(timeout: 30))
        XCTAssertTrue(holdsContent(app))
        capture(app, "sign-in")
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 10) || app.state == .runningBackgroundSuspended)
        app.activate()
        XCTAssertTrue(signIn.waitForExistence(timeout: 30))
        XCTAssertTrue(holdsContent(app))
        capture(app, "return-to-sign-in")
    }
}
