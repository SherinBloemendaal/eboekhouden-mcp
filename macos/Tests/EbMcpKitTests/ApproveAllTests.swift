import Testing

@testable import EbMcpKit

/// What Alles goedkeuren names before one yes goes for all of them, as the Vue app does (`namedInAll` in approvals.ts).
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

    @Test func itSaysHowManyHaveOne() {
        #expect(ApprovalTexts.warned(2, of: 11) == "Bij 2 daarvan staat een waarschuwing: lees die eerst.")
        #expect(ApprovalTexts.warned(3, of: 3) == "Bij allemaal staat een waarschuwing: lees die eerst.")
        #expect(ApprovalTexts.warned(1, of: 1) == "Hierbij staat een waarschuwing: lees die eerst.")
    }
}
