import Testing

@testable import EbMcpKit

/// When the box "Terug naar" says that the proposal changed since the remark was begun.
@Suite struct RemarkAgeTests {
    private var begun: RemarkAge {
        var age = RemarkAge()
        age.open(at: 2)
        return age
    }

    @Test func itIsOldOnceAnotherVersionStandsThere() {
        #expect(!RemarkAge().isOld(at: 3), "no box is open")
        var age = begun
        #expect(!age.isOld(at: 2) && age.isOld(at: 3))
        #expect(!age.isOld(at: 1), "the queue can be a step behind the sheet")
        age.another(3, typed: true)
        #expect(age.isOld(at: 3))
        age.open(at: 3)
        #expect(age.isOld(at: 3), "gone on with in the sheet it is as old as it was")
        age.close()
        age.open(at: 3)
        #expect(!age.isOld(at: 3), "a new one")
    }

    @Test func anOwnChangeMakesItNoOlder() {
        var age = begun
        age.ownChange(from: 2, to: 3)
        age.ownChange(from: 3, to: 4)
        #expect(!age.isOld(at: 4))
        // Somebody else made five, and then he changed something on that: what he wrote before is of before.
        age.another(5, typed: true)
        age.ownChange(from: 5, to: 6)
        #expect(age.isOld(at: 6))
    }

    @Test func withNothingTypedThereIsNothingOld() {
        var age = begun
        age.another(3, typed: false)
        #expect(!age.isOld(at: 3) && age.isOld(at: 4))
        var none = RemarkAge()
        none.another(3, typed: false)
        #expect(none == RemarkAge(), "no box is open")
    }
}
