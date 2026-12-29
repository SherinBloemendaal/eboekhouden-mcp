import AppKit
import EbMcpKit
import SwiftUI

/// The answers of one place on the screen: the queue, the sheet of a statement, the question of Alles goedkeuren. They are dim until what
/// stands above them has been in sight long enough (AnswerGate), and take no press that began before that.
@Observable final class AnswerDesk {
    private(set) var isOpen = false
    @ObservationIgnored private var gate = AnswerGate()
    @ObservationIgnored private var opening: Task<Void, Never>?

    /// What stands above the answers now. `own`: it is another version by a change the user made right here, so it is what he looks at.
    /// `says`: what VoiceOver tells when something else came to stand there.
    func show(_ next: AnswerGate.Shown?, own: Bool = false, says: String? = nil) {
        let was = gate.shown
        guard gate.show(next) else { return }
        if let says, was != nil, next != nil, !own { AccessibilityNotification.Announcement(says).post() }
        open(own: own)
    }

    /// What stood there was behind a sheet.
    func again() {
        gate.cover()
        open(own: false)
    }

    /// Whether the press that is handled now is an answer to `what`.
    func takes(_ what: AnswerGate.Shown) -> Bool { gate.takes(what, Presses.current()) }

    private func open(own: Bool) {
        opening?.cancel()
        isOpen = false
        guard let what = gate.shown else { return }
        let wait = own ? 0 : AnswerGate.wait(doubleClick: NSEvent.doubleClickInterval)
        opening = Task {
            // It counts from when it is on the screen, however busy the app is: after the next turn of the main loop, with all that waits
            // to be drawn drawn. A press that began before that was for what stood there before.
            await withCheckedContinuation { drawn in DispatchQueue.main.async { DispatchQueue.main.async { drawn.resume() } } }
            guard !Task.isCancelled else { return }
            CATransaction.flush()
            gate.seen(what, at: Presses.now, wait: wait)
            if wait > 0 { try? await Task.sleep(for: .seconds(wait)) }
            guard !Task.isCancelled, gate.shown == what else { return }
            isOpen = true
        }
    }
}

/// When a button or a key went down, as macOS has it: a button only tells that it was let go.
enum Presses {
    private static var pointer: TimeInterval?
    private static var key: (down: TimeInterval, held: Bool)?
    private static var watch: Any?

    /// The same clock as that of an event.
    static var now: TimeInterval { ProcessInfo.processInfo.systemUptime }

    static func start() {
        guard watch == nil else { return }
        watch = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .keyDown]) { event in
            if event.type == .leftMouseDown {
                pointer = event.timestamp
            } else if event.isARepeat {
                key?.held = true
            } else {
                key = (event.timestamp, false)
            }
            return event
        }
    }

    /// The press that is handled now.
    static func current() -> AnswerGate.Press {
        let now = now
        // The last event stays the current one. What presses a button without one, such as VoiceOver, comes some time after it.
        guard let event = NSApp.currentEvent, now - event.timestamp < 2 else { return .other(at: now) }
        return switch event.type {
        case .leftMouseDown, .leftMouseUp, .leftMouseDragged: .pointer(down: pointer ?? event.timestamp)
        case .keyDown, .keyUp: .key(down: key?.down ?? event.timestamp, held: key?.held ?? false)
        default: .other(at: now)
        }
    }
}

extension Proposal {
    var shown: AnswerGate.Shown { .init(id: id, revision: revision) }
}

extension View {
    /// Dim, and not to be pressed, until the desk is open. VoiceOver says why.
    func answers(_ desk: AnswerDesk, unless other: Bool = false) -> some View {
        disabled(other || !desk.isOpen)
            .accessibilityHint(desk.isOpen ? "" : "Hier staat net een ander voorstel. Even later kun je antwoorden.")
    }
}
