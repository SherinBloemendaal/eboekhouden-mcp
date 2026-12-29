import AppKit
import EbMcpKit
import SwiftUI

extension Proposal: Identifiable {}

extension ApprovalRecord: Identifiable {
    public var id: UInt64 { proposal.id }
}

/// Akkoord: what waits for the user's answer, and what came of every change an AI client asked for.
struct ApprovalsView: View {
    enum Pane: Hashable { case queue, history }

    let app: AppModel
    @State private var pane: Pane = Launch.firstPane == "history" ? .history : .queue
    @State private var exporter = Exporter()

    static let exportWarning = "Het bestand bevat elk voorstel met wat EB MCP naar e-Boekhouden stuurde en terugkreeg, dus ook boekhoudgegevens: deel het alleen met wie dat mag zien."

    var body: some View {
        // The banners and the export note are in each pane, above its list and beside its detail: the history's
        // inspector would draw the toolbar's edge effect over anything stacked above it (`Screen.hostsBanners`).
        ZStack {
            switch pane {
            case .queue: QueuePane(app: app, exporter: exporter).transition(.opacity)
            case .history: HistoryPane(app: app, exporter: exporter).transition(.opacity)
            }
        }
        .animation(.easeOut(duration: 0.18), value: pane)
        .navigationTitle("Akkoord")
        .toolbar {
            ToolbarItem(placement: .principal) {
                Picker("Weergave", selection: $pane) {
                    Text("Wachtrij (\(app.approvals.count))").tag(Pane.queue)
                    Text("Geschiedenis").tag(Pane.history)
                }
                .pickerStyle(.segmented)
                .fixedSize()
            }
            ToolbarItem {
                Button {
                    exporter.run { try await app.core.approvalsExport() }
                } label: {
                    BusyLabel(title: "Exporteer", busy: exporter.exporting, inToolbar: true)
                }
                .disabled(exporter.exporting)
                .help("Bewaar de geschiedenis van alle voorstellen als bestand")
            }
        }
        .onChange(of: app.openApproval, initial: true) { _, id in
            guard let id, let place = ApprovalTexts.place(of: id, queue: app.approvals.map(\.id), history: app.history.map(\.id)) else { return }
            pane = place == .queue ? .queue : .history
        }
    }
}

// MARK: - The queue

struct QueuePane: View {
    let app: AppModel
    let exporter: Exporter
    @State private var current: UInt64?
    @State private var busy: [UInt64: Busy] = [:]
    @State private var bulk: Busy?
    @State private var feedback: (tone: NoteTone, text: String)?
    @State private var confirming: Pending?
    /// The proposal whose box "Terug naar" is open, here or in the statement sheet, and what is typed in it.
    @State private var returning: UInt64?
    @State private var remark = ""
    @State private var age = RemarkAge()
    /// The statement whose sheet "Afschrift controleren" is open.
    @State private var checking: UInt64?
    /// The answers below the chosen proposal wait a moment when another one comes to stand there.
    @State private var desk = AnswerDesk()
    /// Alles weigeren waits as well when the list became another one. `turn` counts how often it did.
    @State private var listDesk = AnswerDesk()
    @State private var turn: UInt64 = 0

    enum Busy { case approve, refuse, giveBack }

    /// What Alles goedkeuren asks about: the proposals on screen when it was clicked, and only those.
    struct Pending: Identifiable {
        let proposals: [Proposal]
        var id: [UInt64] { ids }
        let signedOut: [String]
        var ids: [UInt64] { proposals.map(\.id) }
        var danger: Int { proposals.filter(\.danger).count }
        var warned: Int { proposals.filter { !ApprovalTexts.warnings($0).isEmpty }.count }
        /// Something to read first: Return cancels then, and never approves.
        var careful: Bool { danger > 0 || warned > 0 }
    }

    private var queue: [Proposal] { app.approvals }
    private var chosen: Proposal? { queue.first { $0.id == current } }
    private var wholeList: AnswerGate.Shown { .init(id: 0, revision: turn) }

    var body: some View {
        VStack(spacing: 0) {
            Banners(app: app)
            ExportNote(core: app.core, exporter: exporter, warning: ApprovalsView.exportWarning)
            if let feedback {
                Note(text: feedback.text, tone: feedback.tone) {
                    Button("Sluiten") { withAnimation { self.feedback = nil } }
                }
                .padding([.horizontal, .top], 16)
                .transition(Motion.slide(.top))
            }
            if queue.isEmpty {
                ContentUnavailableView {
                    Label("Niets wacht op je akkoord", systemImage: "checklist.checked")
                } description: {
                    Text("Vraagt een AI-client een wijziging in een account met akkoord, dan staat die hier. De client wacht er niet op: zodra je hem goedkeurt, voert EB MCP de wijziging uit.")
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .transition(.opacity)
            } else {
                HStack(spacing: 0) {
                    list.frame(width: 320)
                    Divider()
                    ZStack {
                        if let chosen {
                            ProposalDetail(
                                app: app, proposal: chosen, position: (queue.firstIndex { $0.id == chosen.id } ?? 0) + 1,
                                busy: busy[chosen.id], locked: bulk != nil, covered: checking != nil, desk: desk,
                                returning: $returning, remark: $remark, age: age,
                                decide: { if desk.takes(chosen.shown) { decide(chosen, chosen.shown, approve: $0) } }, giveBack: { if desk.takes(chosen.shown) { giveBack(chosen, chosen.shown, remark: $0) } },
                                checkLines: { checking = chosen.id }
                            )
                            .id(chosen.id)
                            .transition(.opacity)
                        }
                    }
                    // Without a least size of its own: SwiftUI measures its height at no width at all, which is higher than the
                    // smallest window, and the whole screen then slides up under the title bar and the answers out of sight.
                    .frame(minWidth: 0, maxWidth: .infinity, minHeight: 0, maxHeight: .infinity, alignment: .bottom)
                    // Never over the notes above it, however low the window is.
                    .clipped()
                    .animation(.easeOut(duration: 0.15), value: current)
                }
                .transition(.opacity)
            }
        }
        .animation(.easeOut(duration: 0.2), value: queue.isEmpty)
        .animation(.easeOut(duration: 0.2), value: feedback?.text)
        .animation(.easeOut(duration: 0.2), value: Banners.key(app))
        .toolbar {
            if !queue.isEmpty {
                // As it is drawn here, and not as it is by the time of the click.
                let shown = queue
                ToolbarItemGroup {
                    Button(role: .destructive) { refuseAll(shown) } label: { BusyLabel(title: "Alles weigeren", busy: bulk == .refuse, inToolbar: true) }
                        .answers(listDesk, unless: bulk != nil)
                    // Its question approves on Return, the one that is being sent back as well: not while that is written.
                    Button { askApproveAll(shown) } label: { BusyLabel(title: "Alles goedkeuren (\(queue.count))", busy: bulk == .approve, inToolbar: true) }
                        .disabled(bulk != nil || returning != nil)
                }
            }
        }
        .onChange(of: queue.map(\.id), initial: true) { before, next in
            current = ApprovalTexts.follow(before: before, next: next, current: current)
            // Answered or sent back, from the sheet or elsewhere: the sheet has nothing left to check.
            if let checking, !next.contains(checking) { self.checking = nil }
            if let returning, !next.contains(returning) { self.returning = nil }
        }
        .onAppear {
            // `--pane statement` opens the demo's statement on its sheet, for screenshots. `--pane remark` has a remark on it, and
            // `--pane statement-remark` one on the sheet.
            if let pane = Launch.firstPane, ["statement", "remark", "statement-remark"].contains(pane), let statement = queue.first(where: { $0.statement != nil }) {
                current = statement.id
                if pane != "remark" { checking = statement.id }
                guard pane != "statement" else { return }
                Task {
                    // After the choice above, that closes a box.
                    try? await Task.sleep(for: .milliseconds(500))
                    returning = statement.id
                    try? await Task.sleep(for: .milliseconds(100))
                    remark = "Regel 2 hoort bij een andere bankrekening."
                }
            }
        }
        .sheet(isPresented: Binding(get: { checking != nil }, set: { if !$0 { checking = nil } })) {
            if let proposal = queue.first(where: { $0.id == checking }) {
                StatementSheet(
                    app: app, proposal: proposal, busy: busy[proposal.id],
                    failure: Binding(get: { feedback?.tone == .bad ? feedback?.text : nil }, set: { if $0 == nil, feedback?.tone == .bad { feedback = nil } }),
                    returning: Binding(get: { returning == proposal.id }, set: { returning = $0 ? proposal.id : nil }), remark: $remark, age: $age,
                    decide: { decide(proposal, $1, approve: $0) },
                    giveBack: { giveBack(proposal, $1, remark: $0) },
                    close: { checking = nil }
                )
            }
        }
        .onChange(of: current) { returning = nil }
        .onChange(of: chosen?.shown, initial: true) { was, now in
            // Under the sheet of a statement it is the sheet that tells.
            if let now, returning == now.id { age.another(now.revision, typed: !remark.isEmpty) }
            desk.show(now, says: checking == nil ? chosen.map { ApprovalTexts.cameToStand($0, before: was) } : nil)
        }
        .onChange(of: queue.map(\.shown), initial: true) {
            turn += 1
            listDesk.show(wholeList)
        }
        // What the sheet covered, or the question of Alles goedkeuren, is in sight only from now on.
        .onChange(of: checking == nil && confirming == nil) { _, uncovered in
            guard uncovered else { return }
            desk.again()
            listDesk.again()
        }
        .inSight(for: desk, listDesk)
        // Each box begins empty.
        .onChange(of: returning) { _, now in
            guard let now else { return age.close() }
            remark = ""
            // The sheet opened it itself, for it can be a step ahead.
            if let proposal = queue.first(where: { $0.id == now }) { age.open(at: proposal.revision) }
        }
        // Wiped, it is about nothing any more: what comes next is about what stands there now.
        .onChange(of: remark.isEmpty) { _, wiped in
            guard wiped, let proposal = queue.first(where: { $0.id == returning }) else { return }
            age.another(proposal.revision, typed: false)
        }
        .onChange(of: app.openApproval, initial: true) { openAsked() }
        .onChange(of: checking) { _, sheet in
            guard sheet == nil else { return }
            // Answered elsewhere while the sheet was open: nothing to choose any more, now or later.
            if let id = app.openApproval, !queue.contains(where: { $0.id == id }) { app.openApproval = nil }
            openAsked()
        }
        // One row per change, so they are told apart at a
        // glance. It stays open while the batch runs, with Goedkeuren busy.
        // Presented with its item, so the sheet keeps its content while it closes instead of shrinking to nothing.
        .sheet(item: Binding(get: { confirming }, set: { if $0 == nil, bulk != .approve { confirming = nil } })) { pending in
            ApproveAllSheet(
                pending: pending,
                arrived: queue.filter { !pending.ids.contains($0.id) }.count,
                busy: bulk == .approve,
                cancel: { confirming = nil },
                approve: { approveAll(pending) }
            )
        }
    }

    /// Chooses the change that was asked for, from a notification for one. Not under the statement sheet: that stays about its own
    /// change, with the box and the text in it, and this one is chosen when it closes. Not while a remark is being written either,
    /// also not once that is done: the answers would then be about another change than the one just looked at. It is in the list.
    private func openAsked() {
        guard checking == nil, let id = app.openApproval, queue.contains(where: { $0.id == id }) else { return }
        app.openApproval = nil
        if returning == nil { current = id }
    }

    private var list: some View {
        List(selection: $current) {
            ForEach(queue) { proposal in
                QueueRow(proposal: proposal, signedOut: app.signedOut.contains(proposal.accountId), now: app.now)
                    .tag(proposal.id)
                    .transition(Motion.slide(.leading))
            }
        }
        .animation(.easeOut(duration: 0.2), value: queue.map(\.id))
        .accessibilityLabel("Wachtrij")
    }

    /// The answer to `proposal` as it stood on the screen: `shown`.
    private func decide(_ proposal: Proposal, _ shown: AnswerGate.Shown, approve: Bool) {
        guard busy[proposal.id] == nil, bulk == nil else { return }
        busy[proposal.id] = approve ? .approve : .refuse
        feedback = nil
        Task {
            do {
                try await app.decide(shown, approve: approve)
            } catch {
                feedback = (.bad, "\(proposal.title): \(message(of: error))")
            }
            busy[proposal.id] = nil
        }
    }

    /// `shown`: the version the remark is sent for.
    private func giveBack(_ proposal: Proposal, _ shown: AnswerGate.Shown, remark: String) {
        guard busy[proposal.id] == nil, bulk == nil else { return }
        busy[proposal.id] = .giveBack
        feedback = nil
        Task {
            do {
                try await app.giveBack(shown, remark: remark)
                // Meanwhile the box of another change can have been opened.
                if returning == proposal.id { returning = nil }
                feedback = (.ok, "Voorstel \(proposal.id) is teruggestuurd naar \(proposal.client) met je opmerking. Er is niets gewijzigd in e-Boekhouden.")
            } catch {
                feedback = (.bad, "\(proposal.title): \(message(of: error))")
            }
            busy[proposal.id] = nil
        }
    }

    private func askApproveAll(_ shown: [Proposal]) {
        guard !shown.isEmpty, bulk == nil, returning == nil else { return }
        confirming = Pending(proposals: shown, signedOut: shown.filter { app.signedOut.contains($0.accountId) }.map(\.account))
    }

    private func approveAll(_ pending: Pending) {
        guard bulk == nil else { return }
        bulk = .approve
        feedback = nil
        Task {
            let result = await app.decideAll(pending.proposals, approve: true)
            let arrived = queue.filter { !pending.ids.contains($0.id) }.count
            let report = ApprovalTexts.report(result, of: pending.proposals, arrived: arrived, approve: true)
            bulk = nil
            confirming = nil
            withAnimation { feedback = (report.warns ? .warn : .ok, report.text) }
        }
    }

    private func refuseAll(_ shown: [Proposal]) {
        guard !shown.isEmpty, bulk == nil, listDesk.takes(wholeList) else { return }
        bulk = .refuse
        feedback = nil
        Task {
            let result = await app.decideAll(shown, approve: false)
            let report = ApprovalTexts.report(result, of: shown, approve: false)
            feedback = (report.warns ? .warn : .ok, report.text)
            bulk = nil
        }
    }
}

/// One proposal in the queue: what it does, to what, for which account and since when.
private struct QueueRow: View {
    let proposal: Proposal
    let signedOut: Bool
    let now: UInt64

    var body: some View {
        let parts = ApprovalTexts.split(proposal.title)
        HStack(alignment: .top, spacing: 10) {
            KindMark(tool: proposal.tool, danger: proposal.danger)
            VStack(alignment: .leading, spacing: 2) {
                TitleText(title: parts.what, lines: 2).fontWeight(.medium)
                if let subject = parts.subject {
                    TitleText(title: subject)
                }
                // The age stays whole beside a long account.
                HStack(spacing: 0) {
                    Text(proposal.account).lineLimit(1)
                    Text(" · \(ApprovalTexts.ago(proposal.askedAt, now: now))").fixedSize()
                }
                .font(.caption).foregroundStyle(.secondary)
                if proposal.danger || signedOut {
                    // In rows: what cannot be undone is never cut short to make room for the other.
                    Flow(spacing: 4) {
                        if proposal.danger { Chip(text: "Niet terug te draaien", tone: .bad) }
                        if signedOut { Chip(text: "Niet ingelogd", tone: .warn) }
                    }
                    .padding(.top, 2)
                }
            }
            Spacer(minLength: 4)
            Text("#\(proposal.id)").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
        }
        .padding(.vertical, 4)
    }
}

/// The kind of change as a small symbol: something new on the accent colour, one that cannot be undone in red.
/// White on a row that is chosen: blue or red on its blue does not show.
struct KindMark: View {
    let tool: String
    let danger: Bool
    @Environment(\.backgroundProminence) private var prominence

    var body: some View {
        let kind = ApprovalTexts.symbol(tool: tool)
        let chosen = prominence == .increased
        Image(systemName: kind.name)
            .font(.system(size: 13, weight: .medium))
            .frame(width: 28, height: 28)
            .foregroundStyle(chosen ? AnyShapeStyle(.white) : danger ? AnyShapeStyle(.red) : kind.adds ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
            .background(
                chosen ? AnyShapeStyle(.white.opacity(0.2)) : danger ? AnyShapeStyle(.red.opacity(0.12)) : kind.adds ? AnyShapeStyle(.tint.opacity(0.12)) : AnyShapeStyle(.fill.tertiary),
                in: .rect(cornerRadius: 7)
            )
            .accessibilityHidden(true)
    }
}

/// The proposal beside the queue, with its answer buttons.
private struct ProposalDetail: View {
    let app: AppModel
    let proposal: Proposal
    let position: Int
    let busy: QueuePane.Busy?
    let locked: Bool
    /// The statement sheet lies over it and shows the box; here only its buttons follow.
    let covered: Bool
    let desk: AnswerDesk
    @Binding var returning: UInt64?
    @Binding var remark: String
    let age: RemarkAge
    let decide: (Bool) -> Void
    let giveBack: (String) -> Void
    let checkLines: () -> Void
    /// How high this pane and its answers are: what is left between the proposal and the answers is for the box.
    @State private var height: CGFloat = 10_000
    @State private var answersHeight: CGFloat = 0
    /// What it is about stays in sight while the box below it is open.
    private static let inSight: CGFloat = 84
    /// What there is for the box, with the usual space around it; when that is low, the space gives way as well.
    private var room: CGFloat { height - Self.inSight - 1 - answersHeight - 28 }
    private var low: Bool { ReturnBox.isLow(room) }

    /// Until when it waits for an answer.
    private var until: String {
        proposal.expiresAt.map { " · wacht tot \(ApprovalTexts.stamp($0))" } ?? ""
    }

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    header
                    if proposal.danger {
                        Note(text: "Dit is niet terug te draaien vanuit EB MCP.", tone: .bad, narrow: true)
                    }
                    if app.signedOut.contains(proposal.accountId) {
                        Note(text: "\(proposal.account) is niet ingelogd in EB MCP. Log eerst in bij Accounts: EB MCP kijkt een wijziging eerst na in e-Boekhouden en verstuurt haar anders niet.", tone: .warn, narrow: true)
                    }
                    VStack(alignment: .leading, spacing: 8) {
                        SectionLabel("Wat er verandert")
                        ProposalLines(lines: proposal.lines)
                    }
                    if proposal.statement != nil {
                        Note(text: "Er is nog niets ingelezen. Wat meegaat kies jij hier, niet de AI-client: \(proposal.client) deed alleen een voorstel voor wat eruit kan.", tone: .info, narrow: true) {
                            Button("Regels controleren", action: checkLines)
                                .buttonStyle(.borderedProminent)
                                .controlSize(.small)
                        }
                    }
                    if let file = proposal.file {
                        VStack(alignment: .leading, spacing: 8) {
                            SectionLabel("Bestand")
                            FilePreviewView(app: app, id: proposal.id, file: file)
                        }
                    }
                }
                .padding(20)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(minHeight: Self.inSight)
            Divider()
            footer.layoutPriority(1)
        }
        .onGeometryChange(for: CGFloat.self, of: \.size.height) { height = $0 }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Chip(text: "#\(proposal.id)")
                Text("Voorstel \(proposal.id) van \(proposal.client)")
                    .font(.subheadline).foregroundStyle(.secondary)
            }
            Text(proposal.title)
                .font(.title2.weight(.semibold))
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Text("\(proposal.account) · gevraagd door \(proposal.client) · \(ApprovalTexts.ago(proposal.askedAt, now: app.now))\(until)")
                .font(.callout).foregroundStyle(.secondary)
        }
    }

    private var footer: some View {
        VStack(alignment: .leading, spacing: 0) {
            if showsBox {
                ReturnBox(
                    client: proposal.client, busy: busy == .giveBack, room: room, remark: $remark, desk: desk,
                    changed: age.isOld(at: proposal.revision), send: giveBack
                ) { returning = nil }
                .padding(.horizontal, 16)
                .padding(.top, low ? 8 : 16)
                .transition(Motion.slide(.bottom))
            }
            // Every answer has a line of its own rather than being cut: beside where it stands, below it, or below each other.
            // Only the buttons decide which, and they stay where they are when the count beside them changes: it takes all the
            // width there is and grows upward.
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .bottom, spacing: 8) {
                    place.frame(minWidth: 110, idealWidth: 110, maxWidth: .infinity, minHeight: 28, alignment: .leading)
                    answers.fixedSize()
                }
                VStack(alignment: .trailing, spacing: 8) {
                    place.frame(idealWidth: 0, maxWidth: .infinity, alignment: .leading)
                    HStack(spacing: 8) { answers }.fixedSize()
                }
                VStack(alignment: .leading, spacing: 8) {
                    place
                    answers
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .controlSize(.large)
            .padding([.horizontal, .bottom], 16)
            // Always whole, and at the bottom: they stay where they are when the box opens.
            .fixedSize(horizontal: false, vertical: true)
            .onGeometryChange(for: CGFloat.self, of: \.size.height) { answersHeight = $0 }
            .padding(.top, !showsBox ? 16 : low ? 8 : 12)
        }
        .animation(.easeOut(duration: 0.2), value: showsBox)
    }

    private var showsBox: Bool { returning == proposal.id && !covered }

    private var place: some View {
        Text("Voorstel #\(proposal.id), \(position) van \(app.approvals.count) in de wachtrij")
            .font(.callout).foregroundStyle(.secondary)
    }

    @ViewBuilder private var answers: some View {
        Button(role: .destructive) { decide(false) } label: { BusyLabel(title: "Weigeren", busy: busy == .refuse) }
            .answers(desk, unless: busy != nil || locked)
        Button {
            guard desk.takes(proposal.shown) else { return }
            withAnimation(.easeOut(duration: 0.2)) { returning = proposal.id }
        } label: {
            Label("Terug naar \(proposal.client)", systemImage: "arrowshape.turn.up.left")
        }
        .answers(desk, unless: busy != nil || locked || returning == proposal.id)
        Button { decide(true) } label: {
            BusyLabel(title: proposal.statement.map { "Inlezen (\($0.included))" } ?? "Goedkeuren", busy: busy == .approve)
        }
        // No keyboard shortcut: Return must never approve, least of all a change that cannot be undone.
        .buttonStyle(.borderedProminent)
        .tint(proposal.danger && proposal.statement == nil ? .red : nil)
        .answers(desk, unless: busy != nil || locked || returning == proposal.id)
    }
}

/// What a proposal changes, as label and value.
struct ProposalLines: View {
    let lines: [ProposalLine]

    var body: some View {
        Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 16, verticalSpacing: 6) {
            ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                GridRow {
                    let warns = ApprovalTexts.isWarning(line.label)
                    Text(line.label)
                        .fontWeight(warns ? .semibold : nil)
                        .foregroundStyle(warns ? AnyShapeStyle(StatusColor.warn.color) : AnyShapeStyle(.secondary))
                        .gridColumnAlignment(.trailing)
                    // All the room there is: a grid gives a column no more than it asks for, and a date then wraps halfway.
                    Text(line.value).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }
}

/// The warnings above a proposal, for where its other lines are not shown.
struct WarningLines: View {
    let proposal: Proposal

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(Array(ApprovalTexts.warnings(proposal).enumerated()), id: \.offset) { _, line in
                VStack(alignment: .leading, spacing: 0) {
                    Text(line.label).fontWeight(.semibold).foregroundStyle(StatusColor.warn.color)
                    Text(line.value).fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .font(.callout)
        .textSelection(.enabled)
    }
}

struct SectionLabel: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
    }
}

/// Sends a proposal back to the AI client with what it should do differently.
struct ReturnBox: View {
    let client: String
    let busy: Bool
    /// Sent back from the statement sheet: what was changed there goes along.
    var statement = false
    /// The height there is for it, where that can be less than it needs. Its own buttons are always in sight: a low box stands
    /// closer together and its field starts with fewer lines, and only then what is above the buttons scrolls.
    var room: CGFloat = .infinity
    @Binding var remark: String
    /// Something lies over it that takes the keys: Cmd+Return is not for this one then.
    var held = false
    /// It is an answer as the others: not to something that only just came to stand there.
    let desk: AnswerDesk
    /// The proposal became another version since the remark was begun.
    let changed: Bool
    let send: (String) -> Void
    let cancel: () -> Void
    @State private var askedHeight: CGFloat = 120
    @FocusState private var focused: Bool

    static func isLow(_ room: CGFloat) -> Bool { room < 166 }
    private var low: Bool { Self.isLow(left) }
    /// What is left of the room below the note that the proposal changed. That one never scrolls away.
    private var left: CGFloat { changed ? room - noteHeight - 8 : room }
    @State private var noteHeight: CGFloat = 0
    private let ring: CGFloat = 4
    private var spacing: CGFloat { low ? 4 : 8 }
    /// How many lines of the remark fit, up to six. What is around them is 96 points high in a low box, which has 12 more for
    /// the space it leaves out, and 114 in any other.
    private var lines: Int { Int(min(6, max(1, (left - (low ? 84 : 114)) / 16))) }

    var body: some View {
        VStack(alignment: .leading, spacing: spacing) {
            if changed {
                Text(ApprovalTexts.changedMeanwhile).fontWeight(.semibold).statusText(.warn)
                    .fixedSize(horizontal: false, vertical: true)
                    .onGeometryChange(for: CGFloat.self, of: \.size.height) { noteHeight = $0 }
            }
            if room.isFinite {
                ScrollView {
                    asked
                        // The ring around the field is drawn outside it.
                        .padding(ring)
                        .onGeometryChange(for: CGFloat.self, of: \.size.height) { askedHeight = $0 }
                }
                .scrollBounceBehavior(.basedOnSize)
                .defaultScrollAnchor(.bottom)
                .frame(minHeight: 32, maxHeight: max(32, askedHeight))
                .padding(-ring)
            } else {
                asked
            }
            ViewThatFits(in: .horizontal) {
                HStack { buttons }
                VStack(alignment: .trailing, spacing: spacing) { buttons }
            }
            .frame(maxWidth: .infinity, alignment: .trailing)
            .fixedSize(horizontal: false, vertical: true)
        }
        .padding(low ? 8 : 12)
        .background(.fill.quinary, in: .rect(cornerRadius: 10))
        // After the box stands there: in the statement sheet the search field would else keep the cursor, and the remark would
        // filter the lines.
        .task {
            focused = true
            await Self.cursorToEnd(of: remark)
        }
    }

    /// A field that gets the cursor selects all it holds, and the next key would then replace a remark that was there already: one
    /// that came along from the queue or the sheet, or from before a rule was made.
    static func cursorToEnd(of remark: String) async {
        guard !remark.isEmpty else { return }
        try? await Task.sleep(for: .milliseconds(60))
        let all = NSRange(location: 0, length: remark.utf16.count)
        let editor = NSApp.windows.lazy.compactMap { $0.firstResponder as? NSTextView }.first { $0.string == remark && $0.selectedRange() == all }
        editor?.setSelectedRange(NSRange(location: all.length, length: 0))
    }

    private var asked: some View {
        VStack(alignment: .leading, spacing: spacing) {
            // What it promises is never cut: below the question where there is no room beside it.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 6) {
                    question
                    Spacer()
                    promise
                }
                VStack(alignment: .leading, spacing: low ? 4 : 6) {
                    HStack(spacing: 6) { question }
                    promise
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            TextField("Bijvoorbeeld: deze regels horen op een andere rekening", text: $remark, axis: .vertical)
                .lineLimit(min(3, lines)...lines)
                .textFieldStyle(.roundedBorder)
                .focused($focused)
                .disabled(busy)
                .onChange(of: remark) { _, text in if text.count > 2000 { remark = String(text.prefix(2000)) } }
                .onKeyPress(.escape) { cancel(); return .handled }
                // Return ends the typing in a field like this and selects all of it.
                .onSubmit { Task { await Self.cursorToEnd(of: remark) } }
        }
    }

    @ViewBuilder private var question: some View {
        Text("Wat moet \(client) anders doen?").fontWeight(.medium)
        HelpTip(text: "\(client) krijgt je tekst als antwoord op zijn aanroep\(statement ? ", samen met wat je in dit scherm hebt aangepast: de regels, de vinkjes en de kolommen" : ""). Dit voorstel gaat uit de wachtrij en staat in Geschiedenis als Teruggestuurd; \(client) kan een nieuw voorstel doen.")
    }

    @ViewBuilder private var buttons: some View {
        Button("Annuleren", action: cancel).disabled(busy)
        Button { send(remark.trimmingCharacters(in: .whitespacesAndNewlines)) } label: {
            BusyLabel(title: "Stuur naar \(client)", busy: busy)
        }
        .buttonStyle(.borderedProminent)
        .keyboardShortcut(.return, modifiers: .command)
        .answers(desk, unless: busy || held || remark.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
    }

    private var promise: some View {
        Chip(text: "Er wordt niets gewijzigd", wraps: true)
    }
}

// MARK: - The history

private struct HistoryPane: View {
    let app: AppModel
    let exporter: Exporter
    @State private var status: ApprovalStatus?
    @State private var search = ""
    @State private var selected: UInt64? = Launch.isDemo && Launch.firstPane == "history" ? 33 : nil
    @State private var clearing = false
    @State private var clearError: String?

    private var records: [ApprovalRecord] { ApprovalTexts.filter(app.history, status: status, query: search) }
    private var chosen: ApprovalRecord? { app.history.first { $0.id == selected } }
    /// How many Leegmaken takes away: what waits, runs or is unknown stays.
    private var over: Int { app.history.filter { ApprovalTexts.isOver($0.status) }.count }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Banners(app: app, narrow: true)
            ExportNote(core: app.core, exporter: exporter, warning: ApprovalsView.exportWarning, narrow: true)
            if let clearError {
                Note(text: clearError, tone: .bad, narrow: true) {
                    Button("Sluiten") { self.clearError = nil }
                }
                .padding(12)
            }
            list
        }
        // Without a least size of its own, as Verzoeken: a note beside an open change would push the sidebar and the details past
        // the edges of a narrow window.
        .frame(minWidth: 0, maxWidth: .infinity, minHeight: 0, maxHeight: .infinity, alignment: .topLeading)
        .animation(.easeOut(duration: 0.2), value: Banners.key(app))
        .searchable(text: $search, placement: .toolbar, prompt: "Zoek op titel, account of nummer")
        .toolbar {
            ToolbarItem {
                Picker("Status", selection: $status) {
                    Text("Alle statussen").tag(ApprovalStatus?.none)
                    Divider()
                    ForEach(ApprovalTexts.statuses, id: \.label) { item in
                        Text(item.label).tag(Optional(item.status))
                    }
                }
                .fixedSize()
            }
            ToolbarItem {
                Button(role: .destructive) { clearing = true } label: { Label("Leegmaken", systemImage: "trash") }
                    .disabled(over == 0)
                    .help("Haal alles weg wat klaar is")
            }
        }
        .alert("Geschiedenis leegmaken?", isPresented: $clearing) {
            Button("Annuleren", role: .cancel) {}
            Button("Leegmaken", role: .destructive, action: clear)
        } message: {
            Text(Words.whole("\(over == 1 ? "1 wijziging gaat weg en komt" : "\(over) wijzigingen gaan weg en komen") niet terug. Wat wacht, loopt of onbekend is, blijft staan. In e-Boekhouden verandert niets.\n\nDezelfde teksten staan ook in Verzoeken, tot de bewaartijd daarvan voorbij is. Wil je ze daar nu ook weg? Klik dan op Verzoeken op Leegmaken.\n\nExports en back-ups ruimt EB MCP niet op. Verwijder die zelf."))
        }
        .inspector(isPresented: Binding(get: { chosen != nil }, set: { if !$0 { selected = nil } })) {
            ZStack {
                if let chosen {
                    RecordDetail(app: app, record: chosen) { selected = nil }
                        .id(chosen.id)
                        .transition(.opacity)
                }
            }
            .animation(.easeOut(duration: 0.15), value: selected)
            .inspectorColumnWidth(min: 340, ideal: 400, max: 560)
        }
        .onChange(of: app.openApproval, initial: true) { _, id in
            // A proposal that still waits is the queue's to open ("Naar de wachtrij"): leave it for the queue.
            guard let id, ApprovalTexts.place(of: id, queue: app.approvals.map(\.id), history: app.history.map(\.id)) == .history else { return }
            status = nil
            search = ""
            selected = id
            app.openApproval = nil
        }
    }

    private func clear() {
        selected = nil
        clearError = nil
        Task {
            do {
                try await app.clearHistory()
            } catch {
                clearError = message(of: error)
            }
        }
    }

    /// The history itself, or why there is nothing to list.
    private var list: some View {
        ZStack {
            if app.history.isEmpty {
                ContentUnavailableView {
                    Label("Nog geen geschiedenis", systemImage: "checklist")
                } description: {
                    Text("Elke wijziging die een AI-client vraagt, met of zonder akkoord, komt hier te staan met wat ervan kwam.")
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if records.isEmpty {
                ContentUnavailableView {
                    Label("Geen wijzigingen voor deze filters", systemImage: "magnifyingglass")
                } description: {
                    Text("Pas de zoekterm of de status aan.")
                } actions: {
                    Button("Filters wissen") { status = nil; search = "" }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                table
            }
        }
        .animation(.easeOut(duration: 0.18), value: records.isEmpty)
    }

    private var table: some View {
        Table(records, selection: $selected) {
            TableColumn("Gevraagd") { record in
                Text(ApprovalTexts.stamp(record.proposal.askedAt)).monospacedDigit().foregroundStyle(.secondary)
            }
            .width(104)
            TableColumn("Wijziging") { record in
                VStack(alignment: .leading, spacing: 2) {
                    // One line: a row of a table does not grow, and a second line would be cut through a name.
                    TitleText(title: record.proposal.title)
                    Text("Voorstel \(record.proposal.id) · \(record.proposal.account)\(record.proposal.client.isEmpty ? "" : " · \(record.proposal.client)")")
                        .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                .padding(.vertical, 3)
            }
            TableColumn("Status") { record in
                let state = ApprovalTexts.status(record)
                // Below each other beside an open change: the title needs the room, to say to whom a mail goes.
                let place = selected == nil ? AnyLayout(HStackLayout(spacing: 4)) : AnyLayout(VStackLayout(alignment: .leading, spacing: 2))
                place {
                    if record.decision == .auto { Chip(text: "Zonder akkoord") }
                    Chip(state.label, status: state.tone)
                }
            }
            // "Zonder akkoord" beside "Uitgevoerd"; what the change was gets the rest.
            .width(selected == nil ? 184 : 112)
        }
    }
}

/// One record of the history: what came of it in words, or what went over the wire.
private struct RecordDetail: View {
    enum Kind: Hashable { case human, tech }

    let app: AppModel
    let record: ApprovalRecord
    let close: () -> Void
    @State private var kind: Kind = .human
    @State private var detail: ApprovalDetail?
    @State private var error: String?
    @State private var settleError: String?
    @State private var copied = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 10) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    // A floor under the width, as in `Note`: measured with no width at all a title grows tall enough to push
                    // the whole window out of place.
                    Text(record.proposal.title).font(.headline).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                        .frame(minWidth: 240, maxWidth: .infinity, alignment: .leading)
                    Button("Details sluiten", systemImage: "xmark", action: close)
                        .labelStyle(.iconOnly)
                        .buttonStyle(.borderless)
                        .help("Sluiten")
                }
                HStack(spacing: 4) {
                    let state = ApprovalTexts.status(record)
                    Chip(state.label, status: state.tone)
                    if record.decision == .auto { Chip(text: "Zonder akkoord") }
                    if record.proposal.danger { Chip(text: "Niet terug te draaien", tone: .bad) }
                }
                Picker("Soort details", selection: $kind) {
                    Text("Overzicht").tag(Kind.human)
                    Text("Technisch").tag(Kind.tech)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
            }
            .padding(16)
            Divider()
            ScrollView {
                ZStack(alignment: .topLeading) {
                    switch kind {
                    case .human: human.transition(.opacity)
                    case .tech: tech.transition(.opacity)
                    }
                }
                .animation(.easeOut(duration: 0.15), value: kind)
                .padding(16)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .task(id: record.status) { load() }
    }

    private var human: some View {
        VStack(alignment: .leading, spacing: 16) {
            let outcome = ApprovalTexts.outcome(record)
            Note(text: outcome.text, tone: NoteTone(outcome.tone)) {
                if record.status == .waiting {
                    Button("Naar de wachtrij") { app.openApproval = record.id }
                }
            }
            if record.status == .unknown, !record.forgotten { settling }
            if let remark = record.remark {
                VStack(alignment: .leading, spacing: 6) {
                    SectionLabel("Je opmerking")
                    Text(remark).textSelection(.enabled)
                }
            }
            if record.forgotten {
                Note(text: Self.cleanedUp, tone: .off)
            } else {
                VStack(alignment: .leading, spacing: 6) {
                    SectionLabel("Wat")
                    ProposalLines(lines: record.proposal.lines)
                }
            }
            VStack(alignment: .leading, spacing: 6) {
                SectionLabel("Wie en wanneer")
                ProposalLines(lines: [
                    ProposalLine(label: "Voorstel", value: "\(record.proposal.id)"),
                    ProposalLine(label: "Gevraagd door", value: record.proposal.client.isEmpty ? "Opgeruimd" : record.proposal.client),
                    ProposalLine(label: "Account", value: record.proposal.account),
                    ProposalLine(label: "Gevraagd", value: ApprovalTexts.stamp(record.proposal.askedAt, full: true)),
                    ProposalLine(label: "Beantwoord", value: record.decidedAt.map { ApprovalTexts.stamp($0, full: true) } ?? "Nog niet"),
                    ProposalLine(label: "Antwoord", value: ApprovalTexts.decision(record.decision, bulk: record.bulk)),
                    ProposalLine(label: "App-versie", value: record.version.isEmpty ? "Onbekend" : record.version),
                ])
            }
        }
    }

    /// Whether the user looked what became of it: until then nothing of it is cleaned up.
    @ViewBuilder private var settling: some View {
        if let at = record.settledAt {
            Note(text: "Nagekeken op \(ApprovalTexts.stamp(at, full: true)). Vanaf die dag telt hoelang EB MCP de inhoud bewaart.", tone: .off)
        } else {
            // The button below the text: beside it the two are wider than the inspector at its narrowest.
            VStack(alignment: .leading, spacing: 8) {
                Note(text: "Heb je in e-Boekhouden gezien wat er is gebeurd? Meld het hier. Tot dan bewaart EB MCP alles van deze wijziging.", tone: .info)
                Button("Ik heb het nagekeken") {
                    do {
                        try app.settle(record.id)
                        settleError = nil
                    } catch {
                        settleError = message(of: error)
                    }
                }
                .controlSize(.small)
            }
        }
        if let settleError { Note(text: settleError, tone: .bad) }
    }

    private static let cleanedUp = "De inhoud is opgeruimd. Alleen dat dit is gebeurd, staat er nog. Kijk voor de rest in e-Boekhouden."

    @ViewBuilder private var tech: some View {
        if record.forgotten {
            Note(text: Self.cleanedUp, tone: .off)
        } else if let error {
            Note(text: error, tone: .bad)
        } else if let detail {
            VStack(alignment: .leading, spacing: 16) {
                HStack {
                    Text(record.proposal.tool).font(.callout.monospaced())
                    Spacer()
                    Button { copy(detail) } label: {
                        Label(copied ? "Gekopieerd" : "Kopieer JSON", systemImage: copied ? "checkmark" : "doc.on.doc")
                            .contentTransition(.opacity)
                    }
                    .controlSize(.small)
                }
                JsonBlock(title: "Argumenten van de client", json: detail.argsJson)
                if !Json.isEmpty(detail.bodyJson) { JsonBlock(title: "Naar e-Boekhouden", json: detail.bodyJson) }
                if let result = detail.resultJson, !Json.isEmpty(result) { JsonBlock(title: "Uitkomst", json: result) }
            }
        } else {
            ProgressView("Technische gegevens laden…").frame(maxWidth: .infinity)
        }
    }

    private func load() {
        do {
            detail = try app.core.approvalGet(id: record.id)
            error = nil
        } catch {
            self.error = message(of: error)
        }
    }

    private func copy(_ detail: ApprovalDetail) {
        let text = "{\n  \"args\": \(Json.pretty(detail.argsJson, indent: 2)),\n  \"body\": \(Json.pretty(detail.bodyJson, indent: 2)),\n  \"result\": \(Json.pretty(detail.resultJson ?? "null", indent: 2))\n}"
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        withAnimation { copied = true }
        Task {
            try? await Task.sleep(for: .seconds(1.6))
            withAnimation { copied = false }
        }
    }
}

struct JsonBlock: View {
    let title: String
    let json: String

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if !title.isEmpty { SectionLabel(title) }
            ScrollView {
                Text(Json.pretty(json))
                    .font(.system(size: 11, design: .monospaced))
                    .textSelection(.enabled)
                    .padding(10)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 260)
            .background(.fill.quinary, in: .rect(cornerRadius: 8))
        }
    }
}

/// Alles goedkeuren's question: what it approves, one change per row, and what to know before.
private struct ApproveAllSheet: View {
    let pending: QueuePane.Pending
    /// Changes that came in while the question was open; they are not part of it.
    let arrived: Int
    let busy: Bool
    let cancel: () -> Void
    let approve: () -> Void

    /// How many rows it names; the rest as "en nog N". One with a warning is always named.
    private static let most = 8
    /// How high the sheet is without its rows: in a low window the rows get what is left, and the buttons stay inside it.
    @Environment(\.windowSize) private var window
    @State private var sheetHeight: CGFloat = 0
    @State private var rowsHeight: CGFloat = 0
    @State private var more = false
    /// Return approves here. The press that opened the question, or a key that is still down, does not.
    @State private var desk = AnswerDesk()
    private static let question = AnswerGate.Shown(id: 0, revision: 0)
    private var rowsLimit: CGFloat {
        sheetHeight == 0 ? 300 : min(300, max(96, SheetRoom.height(.infinity, in: window) - (sheetHeight - rowsHeight)))
    }
    private var named: [Proposal] { ApprovalTexts.namedInAll(pending.proposals, most: Self.most) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 12) {
                Text("\(ApprovalTexts.changes(pending.proposals.count)) goedkeuren?")
                    .font(.title3.weight(.semibold))
                Text("\(Words.stop("Voor \(ApprovalTexts.names(pending.proposals.map(\.account)))")) \(Words.whole("EB MCP voert ze daarna een voor een uit in e-Boekhouden."))")
                    .fixedSize(horizontal: false, vertical: true)
                rows
                ForEach(notes, id: \.text) { note in
                    Text(note.text)
                        .statusText(note.danger ? .bad : nil)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(20)
            Divider()
            HStack {
                // At the button, so it is there as well when the list has to scroll.
                if pending.warned > 0 {
                    Text("\(pending.warned) met een waarschuwing").fontWeight(.semibold).foregroundStyle(StatusColor.warn.color)
                }
                Spacer()
                // With a change that cannot be undone or one with a warning in the batch, Return cancels: it never approves such a batch.
                Button("Annuleren", action: cancel)
                    .keyboardShortcut(pending.careful ? .defaultAction : .cancelAction)
                    .disabled(busy)
                Group {
                    // One button looks like the default, and that is the one Return presses.
                    if pending.careful, pending.danger == 0 {
                        Button(action: answer) { BusyLabel(title: "Goedkeuren", busy: busy) }
                    } else {
                        Button(action: answer) { BusyLabel(title: "Goedkeuren", busy: busy) }
                            .buttonStyle(.borderedProminent)
                            .tint(pending.danger > 0 ? .red : .accentColor)
                            .keyboardShortcut(pending.careful ? nil : .defaultAction)
                    }
                }
                .answers(desk, unless: busy)
                .accessibilityValue(busy ? "Bezig" : "")
            }
            .padding(16)
        }
        .frame(width: 520)
        .onAppear { desk.show(Self.question) }
        .inSight(for: desk)
        .onGeometryChange(for: CGFloat.self, of: \.size.height) { sheetHeight = $0 }
        // Escape cancels too when Annuleren holds Return. The exit command only reaches the sheet while something in it has the
        // focus; the hidden cancel button takes Escape always.
        .onExitCommand { if !busy { cancel() } }
        .background {
            if pending.careful {
                Button("Annuleren", action: cancel)
                    .keyboardShortcut(.cancelAction)
                    .disabled(busy)
                    .hidden()
                    .accessibilityHidden(true)
            }
        }
        .interactiveDismissDisabled(busy)
    }

    private func answer() {
        if desk.takes(Self.question) { approve() }
    }

    private var rows: some View {
        ScrollView {
            VStack(spacing: 0) {
                ForEach(Array(named.enumerated()), id: \.element.id) { index, proposal in
                    if index > 0 { Divider() }
                    row(proposal)
                }
                if pending.proposals.count > named.count {
                    Divider()
                    Text("en nog \(pending.proposals.count - named.count)")
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 7)
                }
            }
        }
        // The list can end just between two rows. As long as there is more below, it says so.
        .onScrollGeometryChange(for: Bool.self) { $0.contentSize.height - $0.visibleRect.maxY > 8 } action: { _, next in more = next }
        .overlay(alignment: .bottom) {
            if more {
                Image(systemName: "chevron.compact.down")
                    .font(.title2.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity)
                    .frame(height: 34, alignment: .bottom)
                    .padding(.bottom, 3)
                    .background(LinearGradient(colors: [.clear, Color(nsColor: .windowBackgroundColor)], startPoint: .top, endPoint: .bottom))
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
                    .transition(.opacity)
            }
        }
        .animation(.easeOut(duration: 0.15), value: more)
        .clipShape(.rect(cornerRadius: 8))
        .frame(maxHeight: rowsLimit)
        .fixedSize(horizontal: false, vertical: true)
        .onGeometryChange(for: CGFloat.self, of: \.size.height) { rowsHeight = $0 }
        .background(.fill.quinary, in: .rect(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(.separator))
    }

    private func row(_ proposal: Proposal) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Text("\(proposal.id)")
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                    .frame(minWidth: 28, alignment: .trailing)
                VStack(alignment: .leading, spacing: 2) {
                    Text(proposal.title)
                        .statusText(proposal.danger ? .bad : nil)
                        .fixedSize(horizontal: false, vertical: true)
                    Text(proposal.account).font(.callout).foregroundStyle(.secondary)
                }
                Spacer(minLength: 8)
                if proposal.danger {
                    Label("Niet terug te draaien", systemImage: "exclamationmark.triangle.fill")
                        .font(.caption)
                        .statusText(.bad)
                        .fixedSize()
                }
            }
            // Below the row and not in its column, so a long one has the whole width.
            if !ApprovalTexts.warnings(proposal).isEmpty {
                WarningLines(proposal: proposal).padding(.leading, 38)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .textSelection(.enabled)
        .accessibilityElement(children: .combine)
    }

    /// The lines under the list.
    private var notes: [(text: String, danger: Bool)] {
        var notes: [(text: String, danger: Bool)] = []
        let danger = pending.danger
        if danger > 0 {
            let who = danger == pending.proposals.count
                ? (danger == 1 ? "Deze is" : "Ze zijn allemaal")
                : "\(danger) daarvan \(danger == 1 ? "is" : "zijn")"
            notes.append(("\(who) niet terug te draaien.", true))
        }
        if !pending.signedOut.isEmpty {
            let one = Set(pending.signedOut).count == 1
            notes.append(("\(ApprovalTexts.names(pending.signedOut)) \(one ? "is" : "zijn") niet ingelogd in EB MCP: EB MCP kan die niet eerst nakijken en verstuurt ze dus niet: ze blijven wachten tot je daar bent ingelogd en ze opnieuw goedkeurt.", false))
        }
        if arrived > 0 {
            notes.append(("Intussen \(arrived == 1 ? "kwam er 1 wijziging" : "kwamen er \(arrived) wijzigingen") bij; die \(arrived == 1 ? "blijft" : "blijven") wachten.", false))
        }
        return notes
    }
}
