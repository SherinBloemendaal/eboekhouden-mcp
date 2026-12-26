import Foundation
import Testing

@testable import EbMcpKit

/// The demo answers through the same interface as the live core, with the invented data of the Vue demo.
@Suite struct DemoTests {
    let core = EbMcp.demo()

    @Test func theDemoServesItsInventedAccounts() {
        #expect(core.isDemo())
        let accounts = core.accountsList()
        #expect(accounts.map(\.account.label) == ["De Korenbloem", "Studio Noordlicht", "Fietsenmaker Van Dijk", "Groenrijk"])
        #expect(accounts.filter { $0.session != nil }.count == 3)
        #expect(accounts[1].account.rights.change == .auto)
        #expect(core.serverInfo().url == "http://127.0.0.1:47821/mcp")
    }

    @Test func fiveChangesWaitAndTheMenuBarSaysSo() {
        #expect(core.approvalsList().map(\.id) == [41, 42, 43, 44, 45])
        let look = core.menubar(updateWaiting: false)
        #expect(look.state == .signedIn)
        #expect(look.title == "5")
        #expect(look.tooltip == "EB MCP: 5 wijzigingen wachten op je akkoord, 3 accounts ingelogd")
        #expect(core.menubar(updateWaiting: true).state == .update)
    }

    @Test func anApprovedChangeHasItsTechnicalData() throws {
        let detail = try core.approvalGet(id: 38)
        #expect(detail.record.status == .done)
        #expect(detail.record.decision == .approved)
        #expect(detail.argsJson.contains("factuurbetaling_ontvangen"))
        #expect(core.approvalsHistory(limit: 2).map(\.proposal.id) == [45, 44])
        #expect(throws: EbError.self) { try core.approvalGet(id: 1) }
    }

    @Test func whatIsOpenIsNotOver() {
        #expect([.waiting, .running, .unknown].allSatisfy { !ApprovalTexts.isOver($0) })
        #expect([.done, .failed, .refused, .lapsed, .withdrawn, .returned].allSatisfy { ApprovalTexts.isOver($0) })
        let settings = EbMcp.demo().settingsGet()
        #expect(settings.historyDays == 90 && settings.requestDays == 14)
        #expect(EbMcp.demo().forgettingNotice()?.contains("ruimt EB MCP op") == true)
    }

    @Test func theRequestLogListsNewestFirstWithoutBodies() throws {
        let log = core.logList()
        // Newest first: the e-Boekhouden call of the last MCP call, then that MCP call.
        guard case .eb(let eb) = log.first, case .mcp(let newest) = log.dropFirst().first else {
            Issue.record("the log does not start with an e-Boekhouden call and its MCP call")
            return
        }
        #expect(eb.parent == newest.id)
        #expect(eb.responseJson == nil)
        #expect(newest.tool == "relatie_verwijderen")
        #expect(newest.resultJson == nil)
        guard case .mcp(let full) = core.logGet(id: newest.id) else {
            Issue.record("log_get found no MCP call \(newest.id)")
            return
        }
        #expect(full.resultJson?.contains("wacht") == true)
        // An e-Boekhouden list call: no answer in the list, the answer with its rows from log_get.
        guard case .eb(let listed) = log.first(where: { $0.eb?.rows ?? 0 > 50 }),
              case .eb(let answered) = core.logGet(id: listed.id) else {
            Issue.record("the demo log has no long list call")
            return
        }
        #expect(listed.responseJson == nil)
        #expect(answered.responseJson?.contains("totalCount") == true)
        #expect(answered.truncated)
        #expect(core.stats(since: nil).mcp == 16)
    }

    @Test func whatNeedsATokenOrAFileIsRefused() async {
        #expect(throws: EbError.NotInDemo) { try core.tokenReveal() }
        #expect(throws: EbError.NotInDemo) { try core.approvalFile(id: 41) }
        await #expect(throws: OpListError.self) { try await core.opItems() }
        // Changes do nothing and answer as done.
        #expect(throws: Never.self) { try core.approvalDecide(id: 41, approve: true) }
        #expect(core.approvalsList().count == 5)
    }

    @Test func theDemoStatementHasASheet() throws {
        let statement = try #require(core.approvalsList().first { $0.id == 45 }?.statement)
        #expect(statement.fileName == "rabobank-november-2026.csv")
        let view = try core.approvalStatement(id: 45)
        #expect(view.totals.included == 13)
        #expect(view.rules.first?.by == .client)
    }
}

/// The live core starts in a folder of its own, on a port of its own, and stops again.
@Suite struct LiveTests {
    @Test func theLiveCoreStartsEmptyOnItsOwnPort() async throws {
        let folder = FileManager.default.temporaryDirectory.appending(path: "eb-mcp-test-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let port = UInt16.random(in: 49_152...65_000)
        let core = try EbMcp.live(
            config: LiveConfig(configDir: folder.path, downloadsDir: nil, port: port),
            listener: EventRelay { _ in }
        )
        #expect(!core.isDemo())
        #expect(core.serverInfo().url == "http://127.0.0.1:\(port)/mcp")
        #expect(core.accountsList().isEmpty)
        #expect(core.approvalsList().isEmpty)
        #expect(core.menubar(updateWaiting: false).state == .signedOut)
        try await core.shutDown()
    }
}

/// The texts that depend on numbers and time read as in the Vue app.
@Suite struct WordsTests {
    @Test func sessionAgeCountsHoursAndMinutes() {
        let start: UInt64 = 1_000_000_000
        #expect(Words.sessionAge(startedAt: start, now: start + 30_000) == "Zojuist ingelogd")
        #expect(Words.sessionAge(startedAt: start, now: start + 12 * 60_000) == "12 min ingelogd")
        #expect(Words.sessionAge(startedAt: start, now: start + 120 * 60_000) == "2 u ingelogd")
        #expect(Words.sessionAge(startedAt: start, now: start + 150 * 60_000) == "2 u 30 min ingelogd")
    }

    @Test func countsAndNamesRead() {
        #expect(Words.waiting(1) == "1 wijziging wacht op je akkoord")
        #expect(Words.waiting(4) == "4 wijzigingen wachten op je akkoord")
        #expect(Words.sessions([]) == "Niet ingelogd")
        #expect(Words.sessions(["De Korenbloem"]) == "1 sessie · De Korenbloem")
        #expect(Words.sessions(["A", "B", "C"]) == "3 sessies")
        #expect(Words.initials("De Korenbloem") == "DK")
        #expect(Words.initials("Groenrijk") == "GR")
        #expect(Words.initials("") == "")
        #expect(Words.number(1_234_567) == "1.234.567")
        #expect(ApprovalTexts.size(3_221_225_472) == "3,0 GB")
        #expect(Words.stop("Voor De Korenbloem") == "Voor De Korenbloem.")
        #expect(Words.stop("Voor Groenrijk B.V.") == "Voor Groenrijk B.V.")
        #expect(Words.whole("naar e-Boekhouden") == "naar e\u{2011}Boekhouden")
    }

    @Test func theDemoAccountsReadAsInThePanel() {
        let lines = EbMcp.demo().accountsList().map(Words.accountLine)
        #expect(lines.count == 4)
        #expect(lines.allSatisfy { !$0.isEmpty })
    }
}

/// The account texts and the sign-in steps behave as in the Vue app.
@Suite struct AccountTextsTests {
    @Test func presetsAndChipsRead() {
        let free = Rights(change: .auto, delete: .ask, send: .ask, heavy: .ask)
        #expect(AccountTexts.preset(of: free)?.label == "Vrij boeken")
        #expect(AccountTexts.chip(free)?.label == "Boekt zelf")
        #expect(AccountTexts.chip(Rights(change: .off, delete: .off, send: .off, heavy: .off)) == nil)
        #expect(AccountTexts.chip(Rights(change: .auto, delete: .auto, send: .ask, heavy: .ask))?.label == "Boekt en verwijdert zelf")
        #expect(AccountTexts.chip(Rights(change: .off, delete: .ask, send: .ask, heavy: .ask))?.label == "Beperkt met akkoord")
        #expect(AccountTexts.preset(of: Rights(change: .ask, delete: .off, send: .ask, heavy: .ask)) == nil)
    }

    @Test func theCodeRowAppearsOnlyWhenAsked() {
        var progress = SigninProgress()
        progress.update(.credentials)
        progress.update(.submit)
        #expect(progress.rows(onePassword: true).map(\.state) == [.done, .running, .waiting])
        progress.update(.code)
        #expect(progress.rows(onePassword: true).map(\.label).contains("Tweestapsverificatie"))
        progress.update(.submit)
        progress.update(.administration)
        progress.update(.done)
        #expect(progress.rows(onePassword: false).allSatisfy { $0.state == .done })
    }

    @Test func aFailureMarksItsStep() {
        var progress = SigninProgress()
        progress.update(.credentials)
        progress.update(.submit)
        progress.update(.failed)
        #expect(progress.rows(onePassword: true).map(\.state) == [.done, .failed, .waiting])
    }

    @Test func aFailureNobodySawBlamesNoStep() {
        #expect(SigninProgress().at(.failed).rows(onePassword: false).allSatisfy { $0.state == .waiting })
        // Seen up to e-Boekhouden, and opened after the end.
        var progress = SigninProgress()
        progress.update(.credentials)
        progress.update(.submit)
        #expect(progress.at(.unknown).rows(onePassword: false).map(\.state) == [.done, .failed, .waiting])
        #expect(progress.at(.submit).rows(onePassword: false) == progress.rows(onePassword: false))
    }

    @Test func theFilterNeedsEveryWord() {
        let items = [
            OpItem(reference: "op://a", title: "e-Boekhouden Studio", vault: "Werk", username: "anna", suggested: true),
            OpItem(reference: "op://b", title: "Bank", vault: "Prive", username: "anna", suggested: false),
        ]
        let found = AccountTexts.filter(items, query: "anna werk")
        #expect(found.suggested.count == 1)
        #expect(found.other.isEmpty)
    }
}

/// How a sign-in ended reads as in the Vue app.
@Suite struct TraceOutcomeTests {
    @Test func outcomesRead() {
        #expect(AccountTexts.outcome(nil).text == "Loopt")
        #expect(AccountTexts.outcome("Done").text == "Gelukt")
        #expect(AccountTexts.outcome("Failed: wachtwoord onjuist").text == "Mislukt")
        #expect(AccountTexts.outcome("Cancelled").text == "Geannuleerd")
        #expect(AccountTexts.outcome("Panic").text == "Onbekende fout")
    }
}

/// The texts of Akkoord behave as in the Vue app.
@Suite struct ApprovalTextsTests {
    @Test func theSelectionFollowsTheQueue() {
        #expect(ApprovalTexts.follow(before: [41, 42, 43], next: [41, 43], current: 42) == 43)
        #expect(ApprovalTexts.follow(before: [41, 42], next: [41], current: 42) == 41)
        #expect(ApprovalTexts.follow(before: [41], next: [], current: 41) == nil)
        #expect(ApprovalTexts.follow(before: [41, 42], next: [41, 42, 44], current: 42) == 42)
    }

    @Test func titlesNamesAndSizesRead() {
        #expect(ApprovalTexts.split("Relatie verwijderen: Papierwerk").what == "Relatie verwijderen")
        #expect(ApprovalTexts.split("Geen dubbele punt").subject == nil)
        // Only at a colon of our own: a name can hold one as well, and begin with a mark.
        #expect(ApprovalTexts.split("Factuur «F: 1» mailen naar «a: b»").subject == nil)
        #expect(ApprovalTexts.split("Factuur «\u{301}F: 1» wijzigen: «Eik: Zn»").subject == "«Eik: Zn»")
        #expect(ApprovalTexts.names(["A", "B", "A", "C"]) == "A, B en C")
        #expect(ApprovalTexts.size(3_482) == "3,4 kB")
        #expect(ApprovalTexts.report(DecideAll(decided: [41, 42], gone: [43]), approve: false).text
            == "2 wijzigingen geweigerd. 1 wijziging was al beantwoord, vervallen of intussen veranderd en is overgeslagen.")
    }

    @Test func theDemoHistoryFiltersAndReads() {
        let history = EbMcp.demo().approvalsHistory(limit: nil)
        #expect(ApprovalTexts.filter(history, status: .waiting, query: "").count == 5)
        #expect(history.allSatisfy { !ApprovalTexts.outcome($0).text.isEmpty })
    }
}

/// The sums of Verzoeken behave as in the Vue app.
@Suite struct LogTextsTests {
    @Test func durationsRead() {
        #expect(LogTexts.duration(640) == "640 ms")
        #expect(LogTexts.duration(4_200) == "4,20 s")
        #expect(LogTexts.waited(47_300) == "47,3 s")
        #expect(LogTexts.waited(252_000) == "4 min 12 s")
        #expect(LogTexts.waitingFor(3_900_000) == "1 u 5 min")
        #expect(LogTexts.initials("De Korenbloem") == "DK")
        #expect(LogTexts.initials("Claude") == "CL")
    }

    @Test func theDemoLogHangsItsCallsUnderTheirParent() {
        let log = EbMcp.demo().logList()
        let rows = LogTexts.timeline(log)
        #expect(rows.allSatisfy { $0.entry.mcp != nil || $0.entry.eb?.parent == nil })
        let children = rows.flatMap { $0.children ?? [] }.count
        #expect(children == log.filter { $0.eb?.parent != nil }.count)
    }

    @Test func theDurationTooltipNamesWorkAndWait() throws {
        let log = EbMcp.demo().logList()
        let now = nowMilliseconds()
        // A call without a wait: only its time.
        let plain = try #require(log.first { $0.mcp?.tool == "relaties" })
        #expect(LogTexts.durationTitle(plain, now: now) == "252 ms")
        // A call that waited and was carried out: work time, then how long it waited.
        let waited = try #require(log.first { $0.mcp?.tool == "relatie_toevoegen" && $0.mcp?.outcome == .ok })
        #expect(LogTexts.durationTitle(waited, now: now) == "503 ms aan het werk, 12,4 s gewacht op akkoord")
        // A call that still waits: how long it has been waiting so far.
        let waiting = try #require(log.first { $0.mcp?.tool == "relatie_verwijderen" })
        let title = LogTexts.durationTitle(waiting, now: now)
        #expect(title.hasPrefix("155 ms aan het werk, wacht al "))
        #expect(title.hasSuffix(" op akkoord"))
        // An e-Boekhouden call: its own time.
        let eb = try #require(log.first { $0.eb != nil })
        #expect(LogTexts.durationTitle(eb, now: now) == LogTexts.duration(eb.eb!.durationMs))
    }

    @Test func aCallThatWaitedHasItsStepsAndParts() throws {
        let log = EbMcp.demo().logList()
        let call = try #require(log.compactMap(\.mcp).first { $0.waitEndedAt != nil && $0.outcome == .ok })
        let now = nowMilliseconds()
        let phases = try #require(LogTexts.phases(call, now: now))
        #expect(phases.prepMs + phases.waitMs + phases.execMs == phases.totalMs)
        let steps = LogTexts.steps(call, calls: log.compactMap(\.eb).filter { $0.parent == call.id }, answer: nil, now: now)
        #expect(steps.map(\.key) == [.received, .prep, .answered, .wait, .approved, .exec, .done])
        let parts = LogTexts.proportions(phases)
        #expect(abs(parts.reduce(0) { $0 + $1.width } - 100) < 0.001)
    }
}

/// The sums of the Dashboard behave as in the Vue app.
@Suite struct StatsTextsTests {
    @Test func barsCoverTheirPeriod() {
        let now = nowMilliseconds()
        let stats = EbMcp.demo().stats(since: StatsTexts.since(.today, now: now))
        let hours = StatsTexts.hourBars(stats.hours, now: now)
        #expect(hours.count == 24)
        #expect(hours.reduce(0) { $0 + $1.eb + $1.mcp + $1.errors } == stats.hours.filter { $0.at >= hours[0].key }.reduce(0) { $0 + $1.eb + $1.mcp + $1.errors })
        #expect(StatsTexts.dayBars(stats.hours, now: now).count == 7)
        #expect(StatsTexts.minuteBars(stats.minutes, now: now).count == 60)
    }

    @Test func theTopIsRound() {
        #expect(StatsTexts.top(peak: 42, live: false) == 50)
        #expect(StatsTexts.top(peak: 3, live: false) == 4)
        #expect(StatsTexts.top(peak: 10, live: true) == 64)
        #expect(StatsTexts.percent(2.38) == "2,4 %")
        #expect(StatsTexts.percent(0) == "0 %")
    }
}

/// The sums and words of "Afschrift controleren" read as in the Vue app.
@Suite struct StatementTextsTests {
    private func row(_ line: UInt64, _ description: String, cents: Int64?, date: String? = "2026-11-06", included: Bool = true, out: LineOut? = nil) -> StatementRow {
        StatementRow(line: line, cells: [date ?? "", description], date: date, description: description, cents: cents, included: included, out: out, overruled: nil)
    }

    /// In a narrow sheet a tick must not change how high a row is: the next click would land on another bank line.
    @Test func aTickDoesNotMoveTheReasonOfALine() {
        func below(_ out: LineOut?, overruled: UInt64? = nil, lit: Bool = false) -> Bool {
            StatementTexts.reasonBelow(
                StatementRow(line: 2, cells: [], date: nil, description: "Naar spaarrekening", cents: 1, included: out == nil, out: out, overruled: overruled),
                lit: lit)
        }
        // A line a rule catches, and the same line ticked all the same.
        #expect(below(.rule(rule: 0)) && below(nil, overruled: 0))
        // A line no rule catches, and the same line unticked.
        #expect(!below(nil) && !below(.user))
        #expect(below(.unreadable(what: "geen datum")) && below(nil, lit: true))
    }

    @Test func amountsAndDatesRead() {
        #expect(StatementTexts.euro(-2_400) == "-24,00")
        #expect(StatementTexts.euro(123_456) == "1.234,56")
        #expect(StatementTexts.euro(5) == "0,05")
        #expect(StatementTexts.euro(123_456_789) == "1.234.567,89")
        #expect(StatementTexts.date("2026-11-06") == "06-11-2026")
        #expect(StatementTexts.cents("-24,00") == -2_400)
        #expect(StatementTexts.cents("1.234,5") == 123_450)
        #expect(StatementTexts.cents("abc") == nil)
    }

    @Test func tabsAndSearchFilter() {
        let rows = [
            row(1, "Datum", cents: nil, date: nil, out: .beforeStart),
            row(2, "Molen De Hoop", cents: -184_000),
            row(3, "Naar spaarrekening", cents: -200_000, included: false, out: .rule(rule: 0)),
        ]
        #expect(StatementTexts.filter(rows, tab: .all, query: "").map(\.line) == [2, 3])
        #expect(StatementTexts.filter(rows, tab: .included, query: "").map(\.line) == [2])
        #expect(StatementTexts.filter(rows, tab: .skipped, query: "").map(\.line) == [3])
        #expect(StatementTexts.filter(rows, tab: .all, query: "molen hoop").map(\.line) == [2])
    }

    @Test func aDraftRuleLightsUpItsLines() {
        var draft = StatementTexts.Draft()
        #expect(StatementTexts.test(draft) == nil)
        draft.text = "  molen "
        let test = StatementTexts.test(draft)
        #expect(test == .contains(text: "molen"))
        let hit = row(2, "Molen De Hoop", cents: -184_000)
        #expect(StatementTexts.hits(test!, hit))
        #expect(!StatementTexts.hits(test!, row(4, "Energie", cents: -100)))
        #expect(StatementTexts.draftNote(draft, test: test, hits: [hit]) == "Raakt 1 regel, samen -1.840,00. Ze lichten op in de lijst.")
        #expect(StatementTexts.hits(.from(date: Day(year: 2026, month: 11, day: 6)), hit))
        #expect(!StatementTexts.hits(.from(date: Day(year: 2026, month: 11, day: 7)), hit))
        #expect(StatementTexts.hits(.outgoing, hit))
    }
}

/// New proposals get a toast once, as in the Vue app.
@Suite struct ToastQueueTests {
    @Test func onlyNewProposalsGetAToast() {
        var queue = ToastQueue()
        queue.update(waiting: [41, 42], onApprovals: false)
        #expect(queue.ids.isEmpty, "the first read is not news")
        queue.update(waiting: [41, 42, 43, 44], onApprovals: false)
        #expect(queue.ids == [44, 43])
        // 43 was answered elsewhere; 45 is new.
        queue.update(waiting: [41, 42, 44, 45], onApprovals: false)
        #expect(queue.ids == [45, 44])
        queue.close(44)
        #expect(queue.ids == [45])
        // On Akkoord a new one gets no toast, and one shown before does not come back.
        queue.update(waiting: [41, 42, 44, 45, 46], onApprovals: true)
        #expect(queue.ids == [45])
        queue.clear()
        queue.update(waiting: [41, 42, 44, 45, 46], onApprovals: false)
        #expect(queue.ids.isEmpty)
    }

    @Test func aPrimedQueueShowsTheFirstRead() {
        var queue = ToastQueue(primed: true)
        queue.update(waiting: [41, 42, 43], onApprovals: false)
        #expect(queue.ids == [43, 42, 41])
    }
}

/// A proposal asked to be opened goes to the queue while it waits there ("Naar de wachtrij"), else to Geschiedenis.
@Suite struct OpenPlaceTests {
    @Test func aWaitingProposalOpensInTheQueue() {
        // Proposal 45 waits, so it is in the queue and in the history at once: the queue wins.
        #expect(ApprovalTexts.place(of: 45, queue: [41, 45], history: [45, 44, 33]) == .queue)
        #expect(ApprovalTexts.place(of: 33, queue: [41, 45], history: [45, 44, 33]) == .history)
        #expect(ApprovalTexts.place(of: 7, queue: [41], history: [33]) == nil)
    }
}

/// The question before quitting says what it costs, as in the Vue app.
@Suite struct QuitWarningTests {
    @Test func theWarningNamesWhatIsLost() {
        #expect(Words.quitWarning(running: 1, waiting: 0) == "Er loopt nog 1 aanroep van een AI-client; die krijgt dan een fout. EB MCP vergeet alle sessies.")
        #expect(Words.quitWarning(running: 0, waiting: 5) == "5 wijzigingen wachten op je akkoord; die blijven wachten tot EB MCP weer draait. EB MCP vergeet alle sessies.")
        #expect(Words.quitWarning(running: 2, waiting: 1).hasPrefix("Er lopen nog 2 aanroepen van een AI-client; die krijgen dan een fout. 1 wijziging wacht op je akkoord; die blijft"))
        #expect(EbMcp.demo().runningCalls() == 1)
    }
}

/// The question before restarting into an update names who is signed out, as in the Vue app.
@Suite struct RestartWarningTests {
    @Test func theWarningNamesTheSessions() {
        #expect(Words.restartWarning(signedIn: []) == "EB MCP start daarna opnieuw. Lopende aanroepen maken eerst af.")
        #expect(Words.restartWarning(signedIn: ["De Korenbloem"]).hasPrefix("De Korenbloem wordt uitgelogd in EB MCP."))
        #expect(Words.restartWarning(signedIn: ["De Korenbloem", "Studio Noordlicht", "Groenrijk"])
            .hasPrefix("De Korenbloem, Studio Noordlicht en Groenrijk worden uitgelogd in EB MCP. Na de herstart"))
    }
}

/// The demo's sign-in asks for a code, so the code entry can be shown and finished, and leaves a diagnosis.
@Suite struct DemoSigninTests {
    @Test func aCodeFinishesTheSignIn() throws {
        let core = EbMcp.demo()
        try core.signIn(id: "demo-groenrijk")
        #expect(core.accountsList().first { $0.account.id == "demo-groenrijk" }?.signin?.step == .code)
        #expect(throws: EbError.self) { try core.signinCode(id: "demo-groenrijk", code: "12") }
        try core.signinCode(id: "demo-groenrijk", code: "123456")
        let view = try #require(core.accountsList().first { $0.account.id == "demo-groenrijk" })
        #expect(view.session != nil && view.signin?.step == .done)
        let trace = try #require(core.signinTraces().first)
        #expect(AccountTexts.outcome(trace.outcome).text == "Gelukt")
        let text = AccountTexts.traceText(trace)
        #expect(text.hasPrefix("Groenrijk, "))
        #expect(text.contains("0,0 s  Inloggegevens gelezen uit de sleutelhanger"))
        #expect(!text.contains("123456"))
    }

    @Test func secondsReadInDutch() {
        #expect(AccountTexts.seconds(1_310) == "1,3 s")
        #expect(!AccountTexts.hasEnded(.cancelled))
        #expect(AccountTexts.hasEnded(.failed))
    }
}

/// Removing an account: a failure keeps the confirmation open with its error, and the next one starts clean.
@Suite struct RemoveConfirmTests {
    @Test func aFailedRemoveStaysOpenAndDoesNotLeak() {
        var confirm = RemoveConfirm()
        confirm.ask("a")
        #expect(confirm.start() == "a")
        #expect(confirm.start() == nil, "no second remove while one runs")
        confirm.failed("Kon niet verwijderen")
        #expect(confirm.id == "a" && confirm.error == "Kon niet verwijderen" && !confirm.busy)
        confirm.close()
        confirm.ask("b")
        #expect(confirm.id == "b" && confirm.error == nil)
        #expect(AccountTexts.removeText(store: .system) == "EB MCP vergeet de sessie van dit account en haalt het wachtwoord uit je sleutelhanger. Je account bij e-Boekhouden zelf blijft bestaan.")
        #expect(AccountTexts.removeText(store: .onePassword) == "EB MCP vergeet de sessie van dit account. Je 1Password-item blijft staan. Je account bij e-Boekhouden zelf blijft bestaan.")
    }
}

/// The date of a new rule starts empty, and the long list and the select-all box behave as in the Vue app.
@Suite struct StatementSheetLogicTests {
    @Test func aDateRuleNeedsADate() {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "Europe/Amsterdam")!
        var draft = StatementTexts.Draft()
        draft.kind = .until
        #expect(StatementTexts.test(draft, calendar: calendar) == nil, "empty at first, so not complete")
        draft.date = calendar.date(from: DateComponents(year: 2026, month: 10, day: 31, hour: 23, minute: 30))
        #expect(StatementTexts.test(draft, calendar: calendar) == .until(date: Day(year: 2026, month: 10, day: 31)))
        draft.kind = .from
        draft.date = calendar.date(from: DateComponents(year: 2026, month: 11, day: 6))
        #expect(StatementTexts.test(draft, calendar: calendar) == .from(date: Day(year: 2026, month: 11, day: 6)))
        draft.date = nil
        #expect(StatementTexts.test(draft, calendar: calendar) == nil, "emptied again")
    }

    @Test func longListsGrowByAPage() {
        #expect(StatementTexts.more(shown: 300, of: 300) == nil)
        #expect(StatementTexts.more(shown: 300, of: 1204) == "Toon nog 300 van 904")
        #expect(StatementTexts.more(shown: 900, of: 1204) == "Toon nog 300 van 304")
        #expect(StatementTexts.more(shown: 1200, of: 1204) == "Toon nog 4 van 4")
    }

    @Test func theSelectAllBoxCanBeMixed() {
        func row(_ line: UInt64, _ on: Bool) -> StatementRow {
            StatementRow(line: line, cells: [], date: nil, description: "", cents: 1, included: on, out: nil, overruled: nil)
        }
        #expect(StatementTexts.allState([row(1, true), row(2, true)]) == .on)
        #expect(StatementTexts.allState([row(1, true), row(2, false)]) == .mixed)
        #expect(StatementTexts.allState([row(1, false)]) == .off)
    }
}

/// The Tauri app's login item is taken over only when it starts the program inside this very bundle.
@Suite struct TauriLoginItemTests {
    private let tauri: [String: Any] = [
        "Label": "EB MCP",
        "ProgramArguments": ["/Applications/EB MCP.app/Contents/MacOS/eb-mcp", "--autostart"],
        "RunAtLoad": true,
    ]

    @Test func itsOwnItemIsTakenOver() {
        #expect(TauriLoginItem.belongs(tauri, toBundleAt: "/Applications/EB MCP.app"))
        #expect(TauriLoginItem.belongs(tauri, toBundleAt: "/Applications/EB MCP.app/"))
        #expect(TauriLoginItem.url(home: URL(filePath: "/Users/x")).path == "/Users/x/Library/LaunchAgents/EB MCP.plist")
    }

    @Test func anythingElseIsLeftAlone() {
        // Another copy of the app, a debug build, another label, nothing to start.
        #expect(!TauriLoginItem.belongs(tauri, toBundleAt: "/Users/x/Applications/EB MCP.app"))
        #expect(!TauriLoginItem.belongs(tauri, toBundleAt: "/repo/macos/build/EB MCP Debug.app"))
        var other = tauri
        other["Label"] = "Iets anders"
        #expect(!TauriLoginItem.belongs(other, toBundleAt: "/Applications/EB MCP.app"))
        other = tauri
        other["ProgramArguments"] = ["/Applications/EB MCP.app/Contents/MacOS/EBMCP"]
        #expect(!TauriLoginItem.belongs(other, toBundleAt: "/Applications/EB MCP.app"))
        other["ProgramArguments"] = nil
        #expect(!TauriLoginItem.belongs(other, toBundleAt: "/Applications/EB MCP.app"))
    }
}
