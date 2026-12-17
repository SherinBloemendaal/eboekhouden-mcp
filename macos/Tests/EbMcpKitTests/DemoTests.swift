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

    @Test func fourChangesWaitAndTheMenuBarSaysSo() {
        #expect(core.approvalsList().map(\.id) == [41, 42, 43, 44])
        let look = core.menubar(updateWaiting: false)
        #expect(look.state == .signedIn)
        #expect(look.title == "4")
        #expect(look.tooltip == "EB MCP: 4 wijzigingen wachten op je akkoord, 3 accounts ingelogd")
        #expect(core.menubar(updateWaiting: true).state == .update)
    }

    @Test func anApprovedChangeHasItsTechnicalData() throws {
        let detail = try core.approvalGet(id: 38)
        #expect(detail.record.status == .done)
        #expect(detail.record.decision == .approved)
        #expect(detail.argsJson.contains("factuurbetaling_ontvangen"))
        #expect(core.approvalsHistory(limit: 2).map(\.proposal.id) == [44, 43])
        #expect(throws: EbError.self) { try core.approvalGet(id: 1) }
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
        #expect(core.stats(since: nil).mcp == 16)
    }

    @Test func whatNeedsATokenOrAFileIsRefused() async {
        #expect(throws: EbError.NotInDemo) { try core.tokenReveal() }
        #expect(throws: EbError.NotInDemo) { try core.approvalFile(id: 41) }
        await #expect(throws: OpListError.self) { try await core.opItems() }
        // Changes do nothing and answer as done.
        #expect(throws: Never.self) { try core.approvalDecide(id: 41, approve: true) }
        #expect(core.approvalsList().count == 4)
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
