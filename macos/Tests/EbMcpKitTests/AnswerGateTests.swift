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

    /// A tick on the sheet makes another version, and there is nothing new to read. It takes no wait away that was there already.
    @Test func anOwnChangeOpensWhenTheOneBeforeWouldHave() {
        let changed = AnswerGate.Shown(id: 1, revision: 2)
        var gate = gate
        gate.show(changed, own: true)
        #expect(!gate.isOpen(at: 99), "not in sight yet")
        var late = gate
        gate.seen(changed, at: 10.2, wait: 1)
        #expect(!gate.takes(changed, .pointer(down: 10.9)) && gate.takes(changed, .pointer(down: 11)))
        late.seen(changed, at: 20, wait: 1)
        #expect(!late.takes(changed, .pointer(down: 19.9)) && late.takes(changed, .pointer(down: 20)), "pressed for the one before")
        // Two ticks after each other, before the first one was drawn.
        let again = AnswerGate.Shown(id: 1, revision: 3)
        var twice = self.gate
        twice.show(changed, own: true)
        twice.show(again, own: true)
        twice.seen(again, at: 20, wait: 1)
        #expect(twice.takes(again, .pointer(down: 20)))
        gate.show(two, own: true)
        gate.seen(two, at: 20, wait: 1)
        #expect(!gate.isOpen(at: 20.9) && gate.isOpen(at: 21), "another proposal is never an own version")
        gate.seen(two, at: 30, wait: 1)
        #expect(gate.isOpen(at: 21), "it was in sight since the first time")
    }

    @Test func whatIsOutOfSightWaitsUnlessItWasSeen() {
        var early = gate, late = gate
        early.hide(at: 10.5)
        #expect(!early.isOpen(at: 99), "it was there too short")
        late.hide(at: 12)
        late.hide(at: 13)
        var changed = late
        late.seen(one, at: 20, wait: 1)
        #expect(!late.takes(one, .pointer(down: 19.9)), "the first half of the double click that brought it back")
        #expect(late.takes(one, .pointer(down: 20)), "it was read before")
        changed.show(two)
        changed.seen(two, at: 20, wait: 1)
        #expect(!changed.isOpen(at: 20.9) && changed.isOpen(at: 21), "this one came while it was hidden")
        // A tick on what stood there only just, and gone before that was drawn.
        var ticked = gate
        ticked.show(.init(id: 1, revision: 2), own: true)
        ticked.hide(at: 10.5)
        ticked.seen(.init(id: 1, revision: 2), at: 20, wait: 1)
        #expect(!ticked.isOpen(at: 20.9))
    }

    @Test func theSheetAndTheQueueSpeakOfOneVersion() {
        #expect(AnswerGate.isWhole(sheet: 2, queue: 2, own: nil))
        #expect(!AnswerGate.isWhole(sheet: 1, queue: 2, own: nil), "the sheet is behind")
        #expect(!AnswerGate.isWhole(sheet: 1, queue: 2, own: 1), "also when it was his own")
        #expect(!AnswerGate.isWhole(sheet: 3, queue: 2, own: nil), "what the third one warns of is not there yet")
        #expect(!AnswerGate.isWhole(sheet: 3, queue: 1, own: 2), "somebody else made it")
        #expect(AnswerGate.isWhole(sheet: 3, queue: 2, own: 3))
    }

    /// An answered proposal is gone for a moment before the next one stands there.
    @Test func whatCameInThePlaceOfAnotherIsNews() {
        var gate = AnswerGate()
        gate.show(one)
        #expect(!gate.isNews, "the first one")
        gate.show(nil)
        #expect(!gate.isNews, "nothing to say yet")
        gate.show(two)
        #expect(gate.isNews)
        gate.show(nil)
        gate.show(two)
        #expect(!gate.isNews, "the same one is back")
        gate.show(.init(id: 2, revision: 2), own: true)
        #expect(!gate.isNews, "he did it himself")
        gate.show(.init(id: 2, revision: 3))
        #expect(gate.isNews)
    }

    @Test func itWaitsLongerThanADoubleClick() {
        for set in [0.0, 0.15, 0.5, 5] { #expect(AnswerGate.wait(doubleClick: set) > set) }
    }
}
