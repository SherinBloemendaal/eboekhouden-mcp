import Foundation
import Testing

@testable import EbMcpKit

/// When the button or the key went down that presses a button on the screen now.
@Suite struct PressLogTests {
    private let enter: UInt16 = 36, space: UInt16 = 49

    @Test func aClickBeganWhenItWentDown() {
        var log = PressLog()
        log.heard(.pointerDown(at: 10, clicks: 1))
        #expect(log.press(last: .pointerUp(at: 13), at: 13) == .pointer(down: 10))
    }

    /// The app was busy for seconds, and the click is as old as it is.
    @Test func howLateItIsHandledChangesNothing() {
        var log = PressLog()
        log.idle(last: .pointerUp(at: 9), at: 9)
        log.heard(.pointerDown(at: 10, clicks: 1))
        #expect(log.press(last: .pointerUp(at: 10.1), at: 60) == .pointer(down: 10))
    }

    @Test func clicksInARowBeganWithTheFirst() {
        var log = PressLog()
        for (click, at) in [(1, 10.0), (2, 10.4), (3, 10.8)] { log.heard(.pointerDown(at: at, clicks: click)) }
        #expect(log.press(last: .pointerUp(at: 10.9), at: 10.9) == .pointer(down: 10))
        log.heard(.pointerDown(at: 10.8, clicks: 1))
        #expect(log.press(last: .pointerUp(at: 10.9), at: 10.9) == .pointer(down: 10), "the same one once more, as when it brings a window back")
        log.heard(.pointerDown(at: 12, clicks: 1))
        #expect(log.press(last: .pointerUp(at: 12.1), at: 12.1) == .pointer(down: 12))
    }

    @Test func aKeyHasItsOwnTime() {
        var log = PressLog()
        log.heard(.keyDown(space, at: 10, again: false))
        log.heard(.keyDown(0, at: 12, again: false))
        #expect(log.press(last: .keyUp(space, at: 12.1), at: 12.1) == .key(down: 10, held: false))
        log.heard(.keyDown(enter, at: 20, again: false))
        log.heard(.keyDown(enter, at: 20.5, again: true))
        #expect(log.press(last: .keyDown(enter, at: 20.5, again: true), at: 20.5) == .key(down: 20, held: true))
        log.heard(.keyDown(enter, at: 22, again: false))
        #expect(log.press(last: .keyDown(enter, at: 22, again: false), at: 22) == .key(down: 22, held: false))
    }

    /// It went down in another program, or in a menu.
    @Test func whatWasNotHeardIsNoAnswer() {
        let one = AnswerGate.Shown(id: 1, revision: 1)
        var gate = AnswerGate()
        gate.show(one)
        gate.seen(one, at: 0, wait: 1)
        var log = PressLog()
        #expect(!gate.takes(one, log.press(last: .pointerUp(at: 50), at: 50)))
        #expect(!gate.takes(one, log.press(last: .keyUp(space, at: 50), at: 50)))
        log.heard(.keyDown(enter, at: 50, again: true))
        #expect(!gate.takes(one, log.press(last: .keyDown(enter, at: 50, again: true), at: 50)))
        log.heard(.pointerDown(at: 51, clicks: 2))
        #expect(!gate.takes(one, log.press(last: .pointerUp(at: 51), at: 51)))
    }

    /// VoiceOver presses without an event: the last one is still there, and was dealt with long ago.
    @Test func withoutAnEventItIsNow() {
        var log = PressLog()
        #expect(log.press(last: nil, at: 5) == .other(at: 5))
        log.heard(.pointerDown(at: 10, clicks: 1))
        for now in [10.2, 11, 12] { log.idle(last: .pointerUp(at: 10.1), at: now) }
        #expect(log.press(last: .pointerUp(at: 10.1), at: 10.3) == .pointer(down: 10), "it can still be of the click")
        #expect(log.press(last: .pointerUp(at: 10.1), at: 10.7) == .other(at: 10.7))
        #expect(PressLog.after < AnswerGate.wait(doubleClick: 0))
    }
}
