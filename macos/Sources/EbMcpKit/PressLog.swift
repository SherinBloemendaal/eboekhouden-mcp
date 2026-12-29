import Foundation

/// When a button or a key went down. macOS says of a button on the screen only that it was let go, so this keeps what went down before.
///
/// Whatever it did not hear of counts as down since always, and AnswerGate takes no such press. As the gate it holds no clock of its own.
public struct PressLog: Sendable {
    /// An event of the mouse or the keyboard, with when it was made.
    public enum Event: Equatable, Sendable {
        /// `clicks`: 1 for a click of its own, 2 for the second one of a double click.
        case pointerDown(at: TimeInterval, clicks: Int)
        case pointerUp(at: TimeInterval)
        /// `again`: the key is held, and the Mac repeats it.
        case keyDown(UInt16, at: TimeInterval, again: Bool)
        case keyUp(UInt16, at: TimeInterval)
        case other(at: TimeInterval)
    }

    /// Of the first click in a row, and of the last one.
    private var pointer: TimeInterval?
    private var last: TimeInterval?
    private var keys: [UInt16: (down: TimeInterval, held: Bool)] = [:]
    /// The event that was dealt with last, and since when.
    private var done: (event: Event, at: TimeInterval)?

    /// How long after it was dealt with an event can still be what presses a button. Shorter than every wait of AnswerGate, so what comes
    /// to stand there by the press itself is not open yet by then.
    static let after: TimeInterval = 0.4

    public init() {}

    /// Before the app does something with it.
    public mutating func heard(_ event: Event) {
        switch event {
        // All clicks of a double click, or of three in a row, are one press, that began with the first. A click that brings a window to
        // the front can come twice, the second time as one of its own.
        case .pointerDown(let at, let clicks) where at != last: (pointer, last) = (clicks > 1 ? pointer ?? -.infinity : at, at)
        case .keyDown(let key, _, again: true): keys[key] = (keys[key]?.down ?? -.infinity, true)
        case .keyDown(let key, let at, again: false): keys[key] = (at, false)
        case .pointerDown, .pointerUp, .keyUp, .other: break
        }
    }

    /// The app has nothing left to do, and `last` is the event it had last.
    public mutating func idle(last: Event?, at now: TimeInterval) {
        guard let last, done?.event != last else { return }
        done = (last, now)
    }

    /// The press that a button acts on now. `last`: the event the app had last. That stays the same long after it was dealt with, and what
    /// presses a button without an event, such as VoiceOver, comes then. How old the event is says nothing: the app can have been busy.
    public func press(last: Event?, at now: TimeInterval) -> AnswerGate.Press {
        guard let last else { return .other(at: now) }
        if let done, done.event == last, now - done.at >= Self.after { return .other(at: now) }
        return switch last {
        case .pointerDown, .pointerUp: .pointer(down: pointer ?? -.infinity)
        case .keyDown(let key, _, _), .keyUp(let key, _): keys[key].map { .key(down: $0.down, held: $0.held) } ?? .key(down: -.infinity, held: true)
        case .other: .other(at: now)
        }
    }
}
