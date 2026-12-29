import AppKit
import EbMcpKit
import Observation

/// The screens of the main window, in the order of the sidebar and of Weergave (Cmd+1 to Cmd+5).
enum Screen: String, CaseIterable, Identifiable {
    case dashboard, accounts, approvals, requests, connect

    var id: String { rawValue }

    var title: String {
        switch self {
        case .dashboard: "Dashboard"
        case .accounts: "Accounts"
        case .approvals: "Akkoord"
        case .requests: "Verzoeken"
        case .connect: "Koppelen"
        }
    }

    var symbol: String {
        switch self {
        case .dashboard: "chart.bar"
        case .accounts: "person.2"
        case .approvals: "checklist"
        case .requests: "list.bullet.rectangle"
        case .connect: "powerplug"
        }
    }
}

/// What the windows show, read from the core and read again whenever the core says something changed.
@Observable
final class AppModel {
    let core: EbMcp
    private(set) var server: ServerInfo
    private(set) var accounts: [AccountView] = [] { didSet { accountsChanged() } }
    private(set) var approvals: [Proposal] = []
    /// Every change an AI client asked for, newest first.
    private(set) var history: [ApprovalRecord] = []
    /// The request log, newest first; read again at most twice a second.
    private(set) var log: [LogEntry] = []
    /// A proposal to show on Akkoord: in the queue while it waits, else in Geschiedenis.
    var openApproval: UInt64?
    private(set) var look: MenubarLook
    private(set) var settings: Settings
    /// The frame of the dots while an AI client is at work.
    private(set) var frame = 0
    var screen: Screen? = .dashboard {
        // Akkoord lists every proposal itself, so the toasts go.
        didSet { if screen == .approvals { toasts.clear() } }
    }
    /// A toast for each new proposal while another screen is open. `--pane toasts` shows the demo's at launch.
    var toasts = ToastQueue(primed: Launch.firstPane == "toasts")
    /// Sign-ins started in the menu bar panel: it shows their steps until Sluiten.
    var panelSignins: Set<String> = []
    /// Running sign-ins that asked for a code: the panel shows their steps wherever they started.
    private(set) var codeAsked: Set<String> = []
    /// How far the last sign-in of each account came. Kept here and not in the sheet: one opened after the end never saw the
    /// steps, and gave the blame to the first.
    private(set) var signinProgress: [String: SigninProgress] = [:]
    /// Why signing an account in or out did not start, until the next try.
    private(set) var accountErrors: [String: String] = [:]
    /// Something the core noticed at startup (a damaged accounts.json it set aside), until it is closed.
    var notice: String?
    /// The accounts an update signed out and that are not signed in again: a banner says so until it is closed.
    private(set) var signedOutByUpdate: Set<String> = []
    /// Archief > Account toevoegen asks the Accounts screen to open its sheet.
    var addRequest = false
    /// Set while Afsluiten signs every session out.
    private(set) var isQuitting = false
    /// An update is downloaded and waits for the user's go: the menu bar icon shows it.
    var updateWaiting = false { didSet { refreshLook() } }
    /// Set when Sparkle relaunches into an update: the sessions are signed out already, so quitting asks nothing.
    var isUpdating = false
    /// Set while EB MCP signs everybody out to install an update: who was signed in before stays kept.
    var isLeaving = false
    /// The clock the session ages count from; moves every 30 seconds.
    private(set) var now = nowMilliseconds()

    /// What is kept of this run for the next one; nil in the demo, that keeps nothing.
    @ObservationIgnored private var lastRun = Launch.isDemo ? nil : LastRunKeeper(version: coreVersion())

    @ObservationIgnored private var recheck: Task<Void, Never>?
    @ObservationIgnored private var logRead: Task<Void, Never>?
    @ObservationIgnored private var clock: Task<Void, Never>?

    init(core: EbMcp) {
        self.core = core
        server = core.serverInfo()
        look = core.menubar(updateWaiting: false)
        settings = core.settingsGet()
        screen = Launch.firstScreen ?? .dashboard
        notice = Launch.showsFirstWeek ? core.forgettingNotice() : core.startupNotice()
        if let count = Launch.updatedAccounts {
            signedOutByUpdate = Set(core.accountsList().prefix(count).map(\.account.id))
        } else if let lastRun {
            signedOutByUpdate = AfterUpdate.signedOut(last: lastRun.before, version: coreVersion(), accounts: core.accountsList().map(\.account.id))
        }
        reload()
        // The scenes begin with sign-ins that ended already; those of the demo failed at e-Boekhouden.
        if Launch.demoScene != nil {
            for view in accounts where AccountTexts.hasEnded(view.signin?.step) { signinProgress[view.account.id, default: .init()].update(.submit) }
        }
        // `--demo --pane signin`: the demo's sign-in of Groenrijk, which asks for a code, started from the panel.
        if Launch.isDemo, Launch.firstPane == "signin", let groenrijk = accounts.first(where: { $0.session == nil }) {
            panelSignins.insert(groenrijk.account.id)
            signIn(groenrijk.account.id)
        }
        if let changes = Launch.changes { Task { [weak self] in await self?.changeStatement(changes) } }
        clock = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(30))
                self?.now = nowMilliseconds()
                // When a session was last used, and so how long it still stands, moves with every call of an AI
                // client: the accounts are read again too.
                self?.accounts = self?.readAccounts() ?? []
            }
        }
    }

    var isDemo: Bool { core.isDemo() }

    /// `--demo --changes`: not by the sheet, so it comes under it as a change of a client does.
    private func changeStatement(_ changes: Launch.Changes) async {
        var included = false
        // The sheet has to be open and read by then.
        try? await Task.sleep(for: .seconds(2))
        while let statement = approvals.first(where: { $0.statement != nil }) {
            _ = try? core.approvalStatementEdit(id: statement.id, revision: statement.revision, edit: .tick(lines: [2], included: included))
            reload()
            guard changes == .often else { return }
            included.toggle()
            try? await Task.sleep(for: .seconds(0.4))
        }
    }

    var activeSessions: [AccountView] {
        accounts.filter { $0.session.map { !$0.expired } ?? false }
    }

    private func readAccounts() -> [AccountView] {
        let accounts = core.accountsList()
        guard let count = Launch.updatedAccounts else { return accounts }
        return accounts.enumerated().map { index, view in
            var view = view
            guard index < count else { return view }
            view.session = nil
            return view
        }
    }

    /// Keeps who is signed in for the next run, and lets an account go from the banner once it is signed in again or removed.
    private func accountsChanged() {
        if !signedOutByUpdate.isEmpty { signedOutByUpdate.formIntersection(signedOut) }
        lastRun?.note(signedIn: activeSessions.map(\.account.id), leaving: isQuitting || isLeaving)
    }

    /// The accounts the banner after an update is about, as the list has them.
    var accountsOutByUpdate: [AccountView] { accounts.filter { signedOutByUpdate.contains($0.account.id) } }

    func closeUpdated() { signedOutByUpdate = [] }

    /// From the banner after an update: signs in the accounts it is about, and not one the user had signed out. Accounts shows how
    /// each goes, and asks for a code there. The core runs a few at a time.
    func signInAfterUpdate() {
        let out = accountsOutByUpdate.filter { !$0.signingIn }.map(\.account.id)
        signedOutByUpdate = []
        screen = .accounts
        for id in out { signIn(id) }
    }

    /// Reads everything again. Cheap: the core answers from memory.
    func reload() {
        server = core.serverInfo()
        accounts = readAccounts()
        for view in accounts {
            let step = view.signin?.step
            if step == .code { codeAsked.insert(view.account.id) } else if !AccountTexts.isRunning(step) { codeAsked.remove(view.account.id) }
        }
        settings = core.settingsGet()
        approvals = core.approvalsList()
        toasts.update(waiting: approvals.map(\.id), onApprovals: screen == .approvals)
        Notifier.shared.forget(except: approvals.map(\.id))
        history = core.approvalsHistory(limit: nil)
        log = core.logList()
        now = nowMilliseconds()
        refreshLook()
    }

    func handle(_ event: Event) {
        switch event {
        case .approvalsArrived(let title, let body, let proposals):
            // The core sends this only while "Melding bij een nieuw voorstel" is on.
            Notifier.shared.post(title: title, body: body, proposals: proposals)
            reload()
        case .logChanged:
            refreshLook()
            readLogSoon()
        case .signin(let event):
            signinProgress[event.accountId, default: .init()].update(event.step)
            reload()
        case .signinAfterPrompt:
            let running = Set(accounts.filter { AccountTexts.isRunning($0.signin?.step) }.map(\.account.id))
            Refocus.afterPrompt(panelSignin: !panelSignins.isDisjoint(with: running))
            reload()
        default:
            reload()
        }
    }

    /// Reads the log again in half a second, however busy the server is.
    private func readLogSoon() {
        guard logRead == nil else { return }
        logRead = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(500))
            guard let self else { return }
            log = core.logList()
            history = core.approvalsHistory(limit: nil)
            logRead = nil
        }
    }

    /// Takes what is over out of the history of approvals; what waits, runs or is unknown stays.
    func clearHistory() async throws {
        defer { history = core.approvalsHistory(limit: nil) }
        _ = try await core.approvalsClear()
    }

    /// The user looked in e-Boekhouden what became of a change with an unknown outcome.
    func settle(_ id: UInt64) throws {
        try core.approvalSettle(id: id)
        history = core.approvalsHistory(limit: nil)
    }

    /// Empties the request log; the dashboard keeps counting.
    func clearLog() async throws {
        // Also after an error: what could not be saved is still gone here.
        defer { log = core.logList() }
        try await core.logClear()
    }

    /// The menu bar icon's state; while busy the core asks to be asked again for the next frame of the dots.
    private func refreshLook() {
        look = core.menubar(updateWaiting: updateWaiting)
        recheck?.cancel()
        guard look.recheckMs > 0 else { return }
        let delay = look.recheckMs
        recheck = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(delay))
            guard !Task.isCancelled, let self else { return }
            // With Verminder beweging on the dots stand still.
            if !Motion.reduced { frame += 1 }
            refreshLook()
        }
    }

    func signIn(_ id: String) {
        accountErrors[id] = nil
        do {
            try core.signIn(id: id)
        } catch {
            accountErrors[id] = message(of: error)
        }
        reload()
    }

    func signInAll() async {
        let core = core
        _ = await Task.detached { core.signInAll() }.value
        reload()
    }

    func signOut(_ id: String) {
        accountErrors[id] = nil
        do {
            try core.signOut(id: id)
        } catch {
            accountErrors[id] = message(of: error)
        }
        reload()
    }

    func signOutAll() {
        core.signOutAll()
        reload()
    }

    /// Accounts that are not signed in now: a change approved for one of them fails.
    var signedOut: Set<String> {
        Set(accounts.filter { $0.session.map(\.expired) ?? true }.map(\.account.id))
    }

    /// Approves or refuses one proposal; EB MCP then runs it in e-Boekhouden by itself.
    /// A yes is for the proposal as it was shown, in that version: one that changed meanwhile is not approved.
    func decide(_ shown: AnswerGate.Shown, approve: Bool) async throws {
        let core = core
        defer { reload() }
        try await Task.detached {
            if approve {
                try core.approvalApprove(id: shown.id, revision: shown.revision)
            } else {
                try core.approvalRefuse(id: shown.id)
            }
        }.value
    }

    /// Answers the proposals that were on screen, and only those.
    func decideAll(_ proposals: [Proposal], approve: Bool) async -> DecideAll {
        let core = core
        let shown = proposals.map { ShownProposal(id: $0.id, revision: $0.revision) }
        let result = await Task.detached {
            approve ? core.approvalsApproveAll(shown: shown) : core.approvalsRefuseAll(ids: shown.map(\.id))
        }.value
        reload()
        return result
    }

    /// Sends a proposal back to its AI client with a remark, as it was `shown`: nothing goes to e-Boekhouden.
    func giveBack(_ shown: AnswerGate.Shown, remark: String) async throws {
        let core = core
        try await Task.detached { try core.approvalReturn(id: shown.id, revision: shown.revision, remark: remark) }.value
        reload()
    }

    /// The sheet "Afschrift controleren" of a statement that waits.
    func statement(_ id: UInt64) async throws -> StatementView {
        let core = core
        return try await Task.detached { try core.approvalStatement(id: id) }.value
    }

    /// One change on that sheet, as it was shown in `revision`; the proposal in the queue follows, so its button counts the same lines.
    func editStatement(_ id: UInt64, revision: UInt64, _ edit: StatementEdit) async throws -> StatementView {
        let core = core
        let view = try await Task.detached { try core.approvalStatementEdit(id: id, revision: revision, edit: edit) }.value
        reload()
        return view
    }

    func account(_ id: String) -> AccountView? {
        accounts.first { $0.account.id == id }
    }

    /// Saves a new account and signs it in once to check it; the password goes straight to the Keychain.
    func addAccount(_ input: AccountInput, password: String?) async throws {
        let core = core
        _ = try await Task.detached { try core.accountAdd(input: input, password: password) }.value
        reload()
    }

    /// `before` is the account as the form got it: only what the user made another than that is changed.
    func updateAccount(_ id: String, before: AccountInput, _ input: AccountInput, password: String?) async throws {
        let core = core
        _ = try await Task.detached { try core.accountUpdate(id: id, before: before, input: input, password: password) }.value
        reload()
    }

    func removeAccount(_ id: String) async throws {
        let core = core
        try await Task.detached { try core.accountRemove(id: id) }.value
        reload()
    }

    func sendCode(_ id: String, _ code: String) async throws {
        let core = core
        try await Task.detached { try core.signinCode(id: id, code: code) }.value
        reload()
    }

    func trace(of id: String) -> SigninTrace? {
        core.signinTraces().first { $0.accountId == id }
    }

    func saveSettings(_ value: Settings) throws {
        _ = try core.settingsSet(value: value)
        settings = core.settingsGet()
        reload()
        applyLook()
    }

    /// Light, dark or the system's look, and whether EB MCP has a Dock icon or lives in the menu bar only.
    func applyLook() {
        NSApp.appearance = switch settings.appearance {
        case .light: NSAppearance(named: .aqua)
        case .dark: NSAppearance(named: .darkAqua)
        case .system: nil
        }
        let policy: NSApplication.ActivationPolicy = settings.showInDock ? .regular : .accessory
        guard NSApp.activationPolicy() != policy else { return }
        // Only when EB MCP was in front: the switch was used here, and another app the user is in stays in front.
        let launched = NSApp.isRunning && NSApp.isActive
        NSApp.setActivationPolicy(policy)
        // Changing the policy deactivates the app and sends the window behind the others, which looks like it closed.
        // Once macOS has applied it, that window comes back to the front.
        // The window in front (Instellingen, where the switch is) stays in front.
        guard launched, let window = NSApp.keyWindow ?? NSApp.mainWindow else { return }
        Task {
            try? await Task.sleep(for: .milliseconds(150))
            guard window.isVisible else { return }
            NSApp.activate()
            window.makeKeyAndOrderFront(nil)
        }
    }

    func cancelSignIn(_ id: String) {
        accountErrors[id] = nil
        do {
            try core.signinCancel(id: id)
        } catch {
            accountErrors[id] = message(of: error)
        }
        reload()
    }

    /// Signs every session out at e-Boekhouden and saves the request log, then lets the app stop.
    func shutDown() async {
        isQuitting = true
        try? await core.shutDown()
    }
}
