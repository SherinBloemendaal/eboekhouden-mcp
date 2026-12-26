import Testing

@testable import EbMcpKit

@Suite struct JsonTests {
    @Test func anAmountStaysWhatWasSent() {
        #expect(Json.line(#"{"prijs": 2.35, "aantal": 120, "korting": 0.85, "totaal": -1234567.89}"#)
            == #"{"aantal":120,"korting":0.85,"prijs":2.35,"totaal":-1234567.89}"#)
        #expect(Json.line("[1840.0, 90412, 9007199254740993, true, false, null]") == "[1840.0,90412,9007199254740993,true,false,null]")
    }

    @Test func textKeepsItsSignsAndStaysText() {
        #expect(Json.line(#"{"naam":"Caf\u00e9 \"Het Plein\"","pad":"a/b","nr":"2.350","regel":"een\ntwee"}"#)
            == #"{"naam":"Café \"Het Plein\"","nr":"2.350","pad":"a/b","regel":"een\ntwee"}"#)
    }

    @Test func prettyHasALinePerValueAndCanStandDeeper() {
        #expect(Json.pretty(#"{"b":[1,{}],"a":{"c":[]}}"#) == """
        {
          "a": {
            "c": []
          },
          "b": [
            1,
            {}
          ]
        }
        """)
        #expect(Json.pretty(#"{"a":1}"#, indent: 2) == "{\n    \"a\": 1\n  }")
    }

    @Test func whatIsNoJsonIsShownAsItCame() {
        #expect(Json.pretty("<html>\n  fout") == "<html>\n  fout")
        #expect(Json.line("<html>\n  fout") == "<html> fout")
        #expect(Json.isEmpty(" null ") && Json.isEmpty("") && !Json.isEmpty("0"))
    }
}
