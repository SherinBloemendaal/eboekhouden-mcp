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

    /// Only who was signed out by the update is named, and the button signs in no other.
    @Test func theWordsAreAboutTheAccountsThatAreStillOut() {
        func text(_ out: [String], of total: Int) -> String { AfterUpdate.text(version: "0.14.10", out: out, total: total) }
        #expect(text(["A"], of: 1).contains("naar 0.14.10 en daarbij is je account uitgelogd."))
        #expect(text(["A", "B"], of: 2).contains("daarbij zijn al je accounts uitgelogd."))
        // One of them is in again, or was out before the update.
        #expect(text(["A"], of: 2).contains("daarbij is A uitgelogd."))
        #expect(text(["A", "B", "C"], of: 4).contains("daarbij zijn A, B en C uitgelogd."))
        #expect(text(["A", "B", "C", "D"], of: 9).contains("daarbij zijn 4 van je 9 accounts uitgelogd."))
        #expect(AfterUpdate.button(out: 2, total: 2) == "Alles inloggen")
        #expect(AfterUpdate.button(out: 1, total: 1) == "Inloggen" && AfterUpdate.button(out: 2, total: 3) == "Inloggen")
    }
}
