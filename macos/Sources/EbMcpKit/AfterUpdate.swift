import Foundation

/// What EB MCP keeps of its last run, to say after an update that the accounts are signed out: which version it was, and which
/// accounts were signed in, by id.
public struct LastRun: Codable, Equatable, Sendable {
    public var version: String
    public var signedIn: [String]

    public init(version: String, signedIn: [String]) {
        self.version = version
        self.signedIn = signedIn
    }
}

/// Keeps the last run in the app's own preferences: no session and no name is in it.
public struct LastRunKeeper {
    private static let key = "lastRun"
    private let defaults: UserDefaults
    private let version: String
    /// The run before this one, as it was when this one began.
    public let before: LastRun?
    private var kept: LastRun?

    public init(version: String, defaults: UserDefaults = .standard) {
        self.version = version
        self.defaults = defaults
        before = defaults.data(forKey: Self.key).flatMap { try? JSONDecoder().decode(LastRun.self, from: $0) }
    }

    /// Who is signed in now. While EB MCP itself signs everybody out to stop or to update (`leaving`), who was signed in before
    /// that stays kept.
    public mutating func note(signedIn: [String], leaving: Bool) {
        let run = LastRun(version: version, signedIn: signedIn.sorted())
        guard !leaving, run != kept, let data = try? JSONEncoder().encode(run) else { return }
        kept = run
        defaults.set(data, forKey: Self.key)
    }
}

/// Sessions live only in memory, so an update signs every account out, and AI clients then wait without a word on the screen.
public enum AfterUpdate {
    /// The accounts that were signed in when an older version stopped and that are still there. None at a first start, after an
    /// ordinary one, after going back to an older version, or when nobody was signed in: then there is nothing to say.
    public static func signedOut(last: LastRun?, version: String, accounts: [String]) -> Set<String> {
        guard let last, version.compare(last.version, options: .numeric) == .orderedDescending else { return [] }
        return Set(last.signedIn).intersection(accounts)
    }

    public static func text(version: String, accounts: Int) -> String {
        "EB MCP is bijgewerkt naar \(version) en daarbij \(accounts == 1 ? "is je account" : "zijn al je accounts") uitgelogd. Log opnieuw in; tot dan kan een AI-client er niets mee."
    }

    public static func button(accounts: Int) -> String { accounts == 1 ? "Inloggen" : "Alles inloggen" }
}
