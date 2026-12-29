import AppKit
import EbMcpKit
import SwiftUI

/// The answers of one place on the screen: the queue, the sheet of a statement, the question of Alles goedkeuren. They are dim until what
/// stands above them has been in sight long enough (AnswerGate), and take no press that began before that.
///
/// The place says so with `.inSight(for:)`: what changes in a window that is hidden, or under another program, was not seen.
@Observable final class AnswerDesk {
    private(set) var isOpen = false
    @ObservationIgnored private var gate = AnswerGate()
    @ObservationIgnored private var opening: Task<Void, Never>?
    @ObservationIgnored fileprivate weak var window: NSWindow?

    /// What stands above the answers now. `own`: it is another version by a change the user made right here, so it is what he looks at.
    /// `says`: what VoiceOver tells when something else came to stand there.
    func show(_ next: AnswerGate.Shown?, own: Bool = false, says: String? = nil) {
        let was = gate.shown
        guard gate.show(next, own: own) else { return }
        if let says, was != nil, next != nil, !own { AccessibilityNotification.Announcement(says).post() }
        // Nothing new to read after an own change.
        open(quietly: own)
    }

    /// What stood there was behind a sheet.
    func again() {
        gate.cover()
        open()
    }

    /// Whether the press that is handled now is an answer to `what`.
    func takes(_ what: AnswerGate.Shown) -> Bool { gate.takes(what, Presses.current()) }

    /// The window came in sight, or went out of it.
    fileprivate func look() {
        if !isSeen { gate.hide(at: Presses.now) }
        // What was open does not blink, and the gate says no until it is drawn again.
        if gate.opens == nil { open(quietly: isOpen) }
    }

    /// In front, on the screen, and not wholly under something else.
    private var isSeen: Bool {
        guard let window else { return false }
        return NSApp.isActive && window.isVisible && window.occlusionState.contains(.visible)
    }

    private func open(quietly: Bool = false) {
        opening?.cancel()
        // The buttons do not blink then, and the gate still says no until it is drawn.
        if !quietly { isOpen = false }
        guard let what = gate.shown, isSeen else { return }
        opening = Task {
            // It counts from when it is on the screen, however busy the app is: after the next turn of the main loop, with all that waits
            // to be drawn drawn. A press that began before that was for what stood there before.
            await withCheckedContinuation { drawn in DispatchQueue.main.async { DispatchQueue.main.async { drawn.resume() } } }
            guard !Task.isCancelled, isSeen else { return }
            CATransaction.flush()
            gate.seen(what, at: Presses.now, wait: AnswerGate.wait(doubleClick: NSEvent.doubleClickInterval))
            while let opens = gate.opens, opens > Presses.now {
                try? await Task.sleep(for: .seconds(opens - Presses.now))
                guard !Task.isCancelled else { return }
            }
            isOpen = gate.isOpen(at: Presses.now)
        }
    }
}

/// Tells the desks in this view when their window comes in sight and when it goes.
private struct Sight: NSViewRepresentable {
    let desks: [AnswerDesk]

    final class Watch: NSView {
        var desks: [AnswerDesk] = []

        override init(frame: NSRect) {
            super.init(frame: frame)
            let center = NotificationCenter.default
            for name in [NSApplication.didBecomeActiveNotification, NSApplication.didResignActiveNotification, NSWindow.didChangeOcclusionStateNotification] {
                center.addObserver(self, selector: #selector(look), name: name, object: nil)
            }
        }

        @available(*, unavailable) required init?(coder: NSCoder) { fatalError("not from a file") }

        override func viewDidMoveToWindow() { look() }

        @objc func look() {
            for desk in desks {
                desk.window = window
                desk.look()
            }
        }
    }

    func makeNSView(context: Context) -> Watch {
        let view = Watch()
        view.desks = desks
        return view
    }

    func updateNSView(_ view: Watch, context: Context) {}
}

/// The presses of this app, as macOS tells of them.
enum Presses {
    private static var log = PressLog()
    private static var watch: Any?

    /// The same clock as that of an event.
    static var now: TimeInterval { ProcessInfo.processInfo.systemUptime }

    static func start() {
        guard watch == nil else { return }
        watch = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .keyDown]) { event in
            log.heard(name(event))
            return event
        }
        // As late as it can be in a turn of the main loop: what an event sets off is done by then. Also while a button is held.
        let idle = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, true, .max) { _, _ in
            MainActor.assumeIsolated { log.idle(last: NSApp.currentEvent.map(name), at: now) }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), idle, .commonModes)
    }

    /// The press that is handled now.
    static func current() -> AnswerGate.Press { log.press(last: NSApp.currentEvent.map(name), at: now) }

    private static func name(_ event: NSEvent) -> PressLog.Event {
        switch event.type {
        case .leftMouseDown: .pointerDown(at: event.timestamp, clicks: event.clickCount)
        case .leftMouseUp, .leftMouseDragged: .pointerUp(at: event.timestamp)
        case .keyDown: .keyDown(event.keyCode, at: event.timestamp, again: event.isARepeat)
        case .keyUp: .keyUp(event.keyCode, at: event.timestamp)
        default: .other(at: event.timestamp)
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
            .accessibilityHint(desk.isOpen ? "" : "Je kunt antwoorden zodra dit even in beeld is geweest.")
    }

    /// What these desks answer to stands in this view.
    func inSight(for desks: AnswerDesk...) -> some View { background(Sight(desks: desks).accessibilityHidden(true)) }
}
