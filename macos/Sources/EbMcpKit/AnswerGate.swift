import Foundation

/// Keeps an answer to what stood on the screen when the button went down.
///
/// Under one row of buttons stands one proposal after another, and a proposal can become another version while somebody looks. So a press
/// that was meant for the one before, the second half of a double click, a key that is held, lands on what nobody read. This says no to
/// it: an answer counts only when the press began after the thing it is for had been in sight for longer than a double click takes.
///
/// All times are in seconds since the computer started, as an event has them. It holds no clock and no window of its own, so a test can
/// put everything in any order.
public struct AnswerGate: Equatable, Sendable {
    /// What stands above the buttons: a proposal, in one of its versions.
    public struct Shown: Hashable, Sendable {
        public let id: UInt64
        public let revision: UInt64

        public init(id: UInt64, revision: UInt64) {
            self.id = id
            self.revision = revision
        }
    }

    /// How a button was pressed.
    public enum Press: Equatable, Sendable {
        /// With the mouse or the trackpad: when it went down.
        case pointer(down: TimeInterval)
        /// With a key: when it went down first, and whether it was held until it repeated.
        case key(down: TimeInterval, held: Bool)
        /// Without one of those, as VoiceOver does it: only this moment is known.
        case other(at: TimeInterval)
    }

    public private(set) var shown: Shown?
    /// From when a press counts. Nothing as long as it is not in sight.
    public private(set) var opens: TimeInterval?

    public init() {}

    /// Something longer than the double click the user set in macOS.
    public static func wait(doubleClick: TimeInterval) -> TimeInterval { max(doubleClick, 0.2) + 0.25 }

    /// Something else is to stand there, or nothing: closed, until it is in sight. Says whether it is something else.
    @discardableResult
    public mutating func show(_ next: Shown?) -> Bool {
        guard next != shown else { return false }
        shown = next
        opens = nil
        return true
    }

    /// The same is there, and was covered: closed again, until it is in sight.
    public mutating func cover() { opens = nil }

    /// It is drawn, since `now`. `wait`: how long from then no press counts.
    public mutating func seen(_ what: Shown, at now: TimeInterval, wait: TimeInterval) {
        guard what == shown, opens == nil else { return }
        opens = now + wait
    }

    public func isOpen(at now: TimeInterval) -> Bool { opens.map { now >= $0 } ?? false }

    /// Whether this press is an answer to `what`.
    public func takes(_ what: Shown, _ press: Press) -> Bool {
        guard what == shown else { return false }
        return switch press {
        case .pointer(let down), .key(let down, held: false), .other(let down): isOpen(at: down)
        case .key(_, held: true): false
        }
    }
}
