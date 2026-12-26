import Testing

@testable import EbMcpKit

@Suite struct TitleTests {
    static let mail = "Factuur «2026-0141» mailen naar «penningmeester@een-lange-naam.example»"

    @Test(arguments: 0..<80) func aNameNeverLosesOneOfItsSigns(most: Int) {
        let title = Words.fit(Self.mail, most)
        #expect(title.filter { $0 == "«" }.count == 2 && title.filter { $0 == "»" }.count == 2, "\(title)")
        #expect(title.hasPrefix("Factuur «2026-0141» mailen naar «") && title.hasSuffix("»"), "\(title)")
        #expect(title.count <= max(most, "Factuur «2026-0141» mailen naar «»".count + 9), "\(title)")
    }

    @Test func aTitleIsShortenedNoMoreThanNeeded() {
        #expect(Words.fit(Self.mail, 200) == Self.mail)
        #expect(Words.fit(Self.mail, 50) == "Factuur «2026-0141» mailen naar «penningm…example»")
        #expect(Words.fit("Relatie wijzigen: «Zorgcentrum De Linde»", 30) == "Relatie wijzigen: «Zorgc…inde»")
    }

    @Test func whereNoNameFitsTheTitleStopsBeforeIt() {
        #expect(Words.heads(Self.mail) == ["Factuur «2026-0141» mailen naar …", "Factuur …"])
        #expect(Words.heads("Mutatie toevoegen: Factuur ontvangen").isEmpty)
        #expect(Words.heads("«Café» verwijderen").isEmpty)
    }

    @Test func ourOwnWordsAreNotTouched() {
        #expect(Words.fit("Mutatie toevoegen: Factuur ontvangen", 10) == "Mutatie toevoegen: Factuur ontvangen")
        #expect(Words.fit("Mutatie «861» verwijderen", 10) == "Mutatie «861» verwijderen")
        // A sign that is never closed is no name.
        #expect(Words.fit("Een « zonder einde, heel erg lang", 10) == "Een « zonder einde, heel erg lang")
    }

    @Test func eachActionOfKoppelenFailsByItsOwnName() {
        #expect(Set(ConnectTexts.Action.allCases.map { ConnectTexts.Failed($0, "fout").title }).count == ConnectTexts.Action.allCases.count)
        #expect(ConnectTexts.Failed(.token, "fout").message == "fout")
        #expect(ConnectTexts.Failed(.renew, "De schijf is vol.").message == "De schijf is vol.\n\nHet huidige token blijft werken.")
        #expect(ConnectTexts.Failed(.link, "fout").message.contains("zet de reservekopie terug"))
    }
}
