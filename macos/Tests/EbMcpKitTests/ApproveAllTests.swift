import Testing

@testable import EbMcpKit

/// What Alles goedkeuren names before one yes goes for all of them.
@Suite struct ApproveAllTests {
    private func proposal(_ id: UInt64, _ labels: String...) -> Proposal {
        Proposal(
            id: id, accountId: "a1", account: "Studio Noord", client: "Claude", tool: "mutatie_toevoegen", title: "Mutatie \(id)",
            lines: labels.map { ProposalLine(label: $0, value: "tekst") }, danger: false, askedAt: 0, file: nil, statement: nil, revision: 1, expiresAt: nil)
    }

    @Test func oneWithAWarningComesFirst() {
        let queue = (1...9).map { proposal($0, "Let op") } + [proposal(10, "Nog niet verstuurd"), proposal(11, "Let op", "Let op, een tweede")]
        let named = ApprovalTexts.namedInAll(queue, most: 8)
        #expect(named.map(\.id) == [10, 11, 1, 2, 3, 4, 5, 6])
        #expect(ApprovalTexts.warnings(named[1]).map(\.label) == ["Let op, een tweede"])
        #expect(ApprovalTexts.warnings(named[2]).isEmpty)
    }

    @Test func oneWithAWarningIsNeverAmongTheRest() {
        let queue = [proposal(1)] + (2...11).map { proposal($0, "Let op, al eerder verstuurd") }
        #expect(ApprovalTexts.namedInAll(queue, most: 8).map(\.id) == Array(2...11))
        #expect(ApprovalTexts.namedInAll([proposal(1), proposal(2)], most: 8).map(\.id) == [1, 2])
    }

    /// The outcome names what was left, and says that something came in meanwhile.
    @Test func theOutcomeSaysWhatWasLeft() {
        let shown = (1...8).map { proposal($0) }
        let some = ApprovalTexts.report(DecideAll(decided: [1, 3], gone: [2]), of: shown, arrived: 1, approve: true)
        #expect(some.warns)
        #expect(some.text.contains("Overgeslagen: 2 (Mutatie 2).") && some.text.contains("1 nieuwe wijziging zat er niet bij en wacht nog."))
        let many = ApprovalTexts.report(DecideAll(decided: [], gone: Array(1...8)), of: shown, approve: true)
        #expect(many.text.contains("5 (Mutatie 5) en nog 3."))
        let all = ApprovalTexts.report(DecideAll(decided: [1], gone: []), of: shown, approve: true)
        #expect(!all.warns && !all.text.contains("Overgeslagen"))
    }

    /// A remark is about the version it was begun at, and says so when another one stands there.
    @Test func aRemarkKnowsWhenItWasBegun() {
        #expect(!ApprovalTexts.isOld(written: nil, now: 3), "no remark is being written")
        #expect(!ApprovalTexts.isOld(written: 3, now: 3))
        #expect(ApprovalTexts.isOld(written: 2, now: 3))
    }
}
