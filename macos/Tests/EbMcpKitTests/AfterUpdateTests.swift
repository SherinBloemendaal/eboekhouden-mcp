import EbMcpKit
import Foundation
import Testing

@Suite struct AfterUpdateTests {
    private let last = LastRun(version: "0.14.9", signedIn: ["a", "b"])

    @Test func itNamesWhoWasSignedInBeforeTheUpdate() {
        #expect(AfterUpdate.signedOut(last: last, version: "0.14.10", accounts: ["a", "b", "c"]) == ["a", "b"])
        // An account that is gone meanwhile has nothing to sign in to.
        #expect(AfterUpdate.signedOut(last: last, version: "0.15.0", accounts: ["b"]) == ["b"])
    }

    @Test func itSaysNothingWhenThereWasNoUpdateOrNobodySignedIn() {
        // A first start, or the first version that keeps this.
        #expect(AfterUpdate.signedOut(last: nil, version: "0.14.10", accounts: ["a"]).isEmpty)
        // An ordinary start, and an older version put back.
        #expect(AfterUpdate.signedOut(last: last, version: "0.14.9", accounts: ["a"]).isEmpty)
        #expect(AfterUpdate.signedOut(last: last, version: "0.14.2", accounts: ["a"]).isEmpty)
        #expect(AfterUpdate.signedOut(last: LastRun(version: "0.14.9", signedIn: []), version: "0.14.10", accounts: ["a"]).isEmpty)
        #expect(AfterUpdate.signedOut(last: last, version: "0.14.10", accounts: []).isEmpty)
    }

    /// The way of an update: signed in, everybody signed out for it, and the new version starts.
    @Test func theSignOutOfTheUpdateItselfIsNotKept() throws {
        let name = "ebmcp-test-\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }

        var old = LastRunKeeper(version: "0.14.9", defaults: defaults)
        #expect(old.before == nil)
        old.note(signedIn: [], leaving: false)
        old.note(signedIn: ["b", "a"], leaving: false)
        old.note(signedIn: ["b"], leaving: true)
        old.note(signedIn: [], leaving: true)

        var new = LastRunKeeper(version: "0.14.10", defaults: defaults)
        new.note(signedIn: [], leaving: false)
        #expect(AfterUpdate.signedOut(last: new.before, version: "0.14.10", accounts: ["a", "b"]) == ["a", "b"])

        // The next start is an ordinary one.
        let again = LastRunKeeper(version: "0.14.10", defaults: defaults)
        #expect(AfterUpdate.signedOut(last: again.before, version: "0.14.10", accounts: ["a", "b"]).isEmpty)
    }

    /// Signed out by the user or by silence before the update: then the update took nothing.
    @Test func whoWasSignedOutBeforeIsNotNamed() throws {
        let name = "ebmcp-test-\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        var old = LastRunKeeper(version: "0.14.9", defaults: defaults)
        old.note(signedIn: ["a"], leaving: false)
        old.note(signedIn: [], leaving: false)
        #expect(AfterUpdate.signedOut(last: LastRunKeeper(version: "0.14.10", defaults: defaults).before, version: "0.14.10", accounts: ["a"]).isEmpty)
    }

    @Test func theWordsFitOneAccountAndMore() {
        #expect(AfterUpdate.text(version: "0.14.10", accounts: 1).contains("daarbij is je account uitgelogd"))
        #expect(AfterUpdate.text(version: "0.14.10", accounts: 3).contains("naar 0.14.10 en daarbij zijn al je accounts uitgelogd"))
        #expect(AfterUpdate.button(accounts: 1) == "Inloggen" && AfterUpdate.button(accounts: 2) == "Alles inloggen")
    }
}
