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
    /// From when a press counted for the version an own change was made on, or for this one before it went out of sight.
    private var earlier: TimeInterval?
    /// Whether what stands there came in the place of something else, and not by a change of the user: that is to be said aloud. Between
    /// the two there can be nothing for a moment.
    public private(set) var isNews = false
    private var before: Shown?

    public init() {}

    /// Something longer than the double click the user set in macOS.
    public static func wait(doubleClick: TimeInterval) -> TimeInterval { max(doubleClick, 0.2) + 0.25 }

    /// Something else is to stand there, or nothing: closed, until it is in sight. Says whether it is something else.
    ///
    /// `own`: it is another version by a change the user made right there, so nothing new to read. It opens once it is in
    /// sight, and not before the one before would have.
    @discardableResult
    public mutating func show(_ next: Shown?, own: Bool = false) -> Bool {
        guard next != shown else { return false }
        earlier = own && next?.id == shown?.id ? opens ?? earlier : nil
        shown = next
        opens = nil
        isNews = next != nil && before != nil && next != before && !own
        before = next ?? before
        return true
    }

    /// The same is there, and was covered: closed again, until it is in sight.
    public mutating func cover() { (opens, earlier) = (nil, nil) }

    /// It went out of sight. What was open was seen, so that is open again as soon as it is back, but not for a press that began before:
    /// a double click can bring the window back with its first half. What was not open yet waits again.
    public mutating func hide(at now: TimeInterval) {
        if isOpen(at: now) {
            (opens, earlier) = (nil, now)
        } else if opens != nil || earlier.map({ $0 > now }) ?? false {
            cover()
        }
    }

    /// It is drawn, since `now`. `wait`: how long from then no press counts, but for an own change and for what was seen
    /// before.
    public mutating func seen(_ what: Shown, at now: TimeInterval, wait: TimeInterval) {
        guard what == shown, opens == nil else { return }
        opens = earlier.map { max($0, now) } ?? now + wait
    }

    /// Whether the sheet of a statement shows one version: its lines come from the core, and what the proposal warns of from the queue,
    /// that can be a step behind. Only after a change made on the sheet itself (`own`) there is nothing in the queue to wait for.
    public static func isWhole(sheet: UInt64, queue: UInt64, own: UInt64?) -> Bool {
        sheet == queue || sheet > queue && sheet == own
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
