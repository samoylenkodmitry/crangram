import XCTest

@MainActor
final class CranGramLaunchTests: RobotTestCase {
    func testColdLaunchAndReturnToSignIn() {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "dev.cranpose.crangram")
        app.launch()
        checkSignInAndReturn(app)
    }
}

@MainActor
final class CranGramLinkLaunchTests: RobotTestCase {
    func testTelegramLinkOpensSignIn() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "dev.cranpose.crangram")
        let post = try XCTUnwrap(URL(string: "tg://resolve?domain=public_test&post=45&t=83"))
        app.open(post)
        checkSignInAndReturn(app, link: post)
    }
}

@MainActor
private extension RobotTestCase {
    func checkSignInAndReturn(_ app: XCUIApplication, link: URL? = nil) {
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
        if let link {
            XCUIDevice.shared.system.open(link)
            XCTAssertTrue(app.wait(for: .runningForeground, timeout: 30))
        } else {
            app.activate()
        }
        XCTAssertTrue(signIn.waitForExistence(timeout: 30))
        XCTAssertTrue(holdsContent(app))
        capture(app, "return-to-sign-in")
    }
}
