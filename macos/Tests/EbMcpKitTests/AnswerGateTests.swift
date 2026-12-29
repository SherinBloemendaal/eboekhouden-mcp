import Foundation
import Testing

@testable import EbMcpKit

/// An answer is for what stood on the screen when the button went down.
@Suite struct AnswerGateTests {
    private let one = AnswerGate.Shown(id: 1, revision: 1)
    private let two = AnswerGate.Shown(id: 2, revision: 1)

    /// `one` in sight since 10, and to be answered from 11 on.
    private var gate: AnswerGate {
        var gate = AnswerGate()
        gate.show(one)
        gate.seen(one, at: 10, wait: 1)
        return gate
    }

    @Test func aPressCountsFromAWhileAfterItIsInSight() {
        #expect(!AnswerGate().takes(one, .other(at: 99)))
        for (down, counts) in [(9.9, false), (10.9, false), (11, true), (60, true)] {
            #expect(gate.takes(one, .pointer(down: down)) == counts, "\(down)")
            #expect(gate.takes(one, .key(down: down, held: false)) == counts, "\(down)")
            #expect(gate.takes(one, .other(at: down)) == counts, "\(down)")
        }
        #expect(!gate.takes(one, .key(down: 60, held: true)), "a key that is held is no answer")
    }

    /// The first press answers one, and the second half of the double click comes when the next one is there already.
    @Test func aDoubleClickNeverReachesTheNext() {
        var gate = gate
        #expect(gate.takes(one, .pointer(down: 20)))
        gate.show(two)
        #expect(!gate.takes(two, .pointer(down: 20.3)), "not in sight yet")
        gate.seen(two, at: 20.1, wait: AnswerGate.wait(doubleClick: 0.5))
        #expect(!gate.takes(two, .pointer(down: 20.3)))
        #expect(!gate.takes(two, .pointer(down: 20.6)), "as late as a double click can be")
        #expect(gate.takes(two, .pointer(down: 21)))
        #expect(!gate.takes(one, .pointer(down: 21)), "that one is not there any more")
    }

    /// The button went down for one, and was let go when the other stood there.
    @Test func aButtonThatWentDownBeforeIsForWhatStoodThereThen() {
        var gate = gate
        gate.show(two)
        gate.seen(two, at: 30, wait: 1)
        #expect(!gate.takes(two, .pointer(down: 29.9)), "held for a while and let go long after")
        #expect(gate.takes(two, .pointer(down: 31)))
    }

    @Test func anotherVersionIsAnotherThing() {
        var gate = gate
        let changed = AnswerGate.Shown(id: 1, revision: 2)
        #expect(!gate.takes(changed, .pointer(down: 20)))
        gate.show(changed)
        gate.seen(one, at: 21, wait: 0)
        #expect(!gate.isOpen(at: 99), "the one before was drawn, and not this one")
        gate.seen(changed, at: 21, wait: 1)
        #expect(gate.isOpen(at: 22) && !gate.takes(one, .pointer(down: 22)))
        gate.show(changed)
        #expect(gate.isOpen(at: 22), "the same once more changes nothing")
        gate.cover()
        #expect(!gate.isOpen(at: 99))
    }

    @Test func itWaitsLongerThanADoubleClick() {
        for set in [0.0, 0.15, 0.5, 5] { #expect(AnswerGate.wait(doubleClick: set) > set) }
    }
}
