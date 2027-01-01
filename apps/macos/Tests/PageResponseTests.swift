import XCTest
@testable import OperaLibre

final class PageResponseTests: XCTestCase {
    func testAttachmentsAreSavedAndPagesShown() {
        XCTAssertEqual(
            pageResponseAction(status: 200, disposition: "Attachment; filename=\"Book.zip\"", canShow: true, replacesApp: true),
            .save)
        XCTAssertEqual(pageResponseAction(status: 200, disposition: nil, canShow: false, replacesApp: true), .save)
        XCTAssertEqual(pageResponseAction(status: 200, disposition: nil, canShow: true, replacesApp: false), .show)
    }

    func testARefusedDownloadNeverReplacesTheApp() {
        for status in [401, 404, 429, 500] {
            guard case .refuse = pageResponseAction(
                status: status, disposition: nil, canShow: true, replacesApp: true)
            else { return XCTFail("\(status) would be shown in place of the app") }
        }
        // The app's own page and frames inside it still show what they got.
        XCTAssertEqual(pageResponseAction(status: 404, disposition: nil, canShow: true, replacesApp: false), .show)
    }
}
