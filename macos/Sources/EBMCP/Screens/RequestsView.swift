import EbMcpKit
import SwiftUI

/// Verzoeken: every MCP call and the e-Boekhouden calls it made, live, with what went over the wire.
struct RequestsView: View {
    enum Source: Hashable { case all, mcp, eb }

    let app: AppModel
    @State private var source: Source = .all
    @State private var search = ""
    @State private var client: String?
    @State private var account: String?
    @State private var errorsOnly = false
    @State private var selected: UInt64?
    @State private var frozen: [LogEntry]?
    @State private var clearing = false
    @State private var clearError: String?
    @State private var exporter = Exporter()
    /// The clock of the waits that still count; moves every second while a listed call waits or runs after one.
    @State private var now = nowMilliseconds()

    /// What the list shows: the live log, or the log as it was when the user paused it.
    private var entries: [LogEntry] { frozen ?? app.log }
    private var pending: Int {
        guard let frozen else { return 0 }
        let newest = frozen.map(\.id).max() ?? 0
        return app.log.filter { $0.id > newest }.count
    }

    private var rows: [LogRow] {
        let pass = { (entry: LogEntry) in
            LogTexts.matches(entry, client: client, account: account, errorsOnly: errorsOnly, search: search)
        }
        switch source {
        case .mcp: return entries.filter { $0.mcp != nil && pass($0) }.map { LogRow(entry: $0, children: nil) }
        case .eb: return entries.filter { $0.eb != nil && pass($0) }.map { LogRow(entry: $0, children: nil) }
        case .all:
            return LogTexts.timeline(entries).filter { row in pass(row.entry) || (row.children ?? []).contains { pass($0.entry) } }
        }
    }

    /// The bars share one scale: the longest work time listed, so one long wait does not shrink every other row.
    private var scale: UInt64 { max(1000, entries.map { LogTexts.work($0, now: now) }.max() ?? 0) }
    private var hasWait: Bool { rows.contains { $0.entry.mcp?.waitStartedAt != nil } }
    private var live: Bool {
        entries.contains { entry in
            guard let call = entry.mcp else { return false }
            return call.waitStartedAt != nil && (call.outcome == .waiting || call.outcome == .running)
        }
    }

    private var chosen: LogEntry? { entries.first { $0.id == selected } }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Banners(app: app, narrow: true)
            ExportNote(core: app.core, exporter: exporter, warning: "Het bestand bevat je verzoeken met de antwoorden van e-Boekhouden, dus ook boekhoudgegevens: deel het alleen met wie dat mag zien.", narrow: true)
            if let clearError {
                Note(text: clearError, tone: .bad, narrow: true) {
                    Button("Sluiten") { self.clearError = nil }
                }
                .padding([.horizontal, .top], 16)
                .transition(Motion.slide(.top))
            }
            filters
            if hasWait {
                legend.transition(.opacity)
            }
            Divider()
            ZStack {
                if entries.isEmpty {
                    ContentUnavailableView {
                        Label("Nog geen verzoeken", systemImage: "tray")
                    } description: {
                        Text(Words.whole("Elke MCP-aanroep en de aanroepen naar e-Boekhouden die hij veroorzaakt, verschijnen hier. EB MCP bewaart de laatste 1000, ook na een herstart of update, tot je ze leegmaakt."))
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else if rows.isEmpty {
                    ContentUnavailableView {
                        Label("Geen verzoeken voor deze filters", systemImage: "line.3.horizontal.decrease")
                    } description: {
                        Text("Pas de zoekterm of de filters aan.")
                    } actions: {
                        Button("Filters wissen", action: clearFilters)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    table
                }
            }
            .animation(.easeOut(duration: 0.18), value: rows.isEmpty)
        }
        // Without a least size of its own: beside an open call the filters are wider than a narrow window has, and the sidebar and
        // the details would slide past its edges. Now the list goes on under the details, and the notes wrap in what is in sight.
        .frame(minWidth: 0, maxWidth: .infinity, minHeight: 0, maxHeight: .infinity, alignment: .topLeading)
        .animation(.easeOut(duration: 0.2), value: hasWait)
        .animation(.easeOut(duration: 0.2), value: clearError)
        .animation(.easeOut(duration: 0.2), value: Banners.key(app))
        .navigationTitle("Verzoeken")
        .searchable(text: $search, placement: .toolbar, prompt: "Zoek op tool of pad")
        .toolbar {
            ToolbarItem(placement: .principal) {
                Picker("Bron", selection: $source) {
                    Text("Alles (\(entries.count))").tag(Source.all)
                    Text("MCP (\(entries.filter { $0.mcp != nil }.count))").tag(Source.mcp)
                    Text("e-Boekhouden (\(entries.filter { $0.eb != nil }.count))").tag(Source.eb)
                }
                .pickerStyle(.segmented)
                .fixedSize()
            }
            ToolbarItemGroup {
                Button {
                    exporter.run { try await app.core.logExport() }
                } label: {
                    BusyLabel(title: "Exporteer", busy: exporter.exporting, inToolbar: true)
                }
                .disabled(exporter.exporting)
                .help("Bewaar de log als bestand")
                Button(role: .destructive) { clearing = true } label: { Label("Leegmaken", systemImage: "trash") }
                    .disabled(app.log.isEmpty)
                    .help("Haal alle verzoeken weg")
            }
        }
        .inspector(isPresented: Binding(get: { chosen != nil }, set: { if !$0 { selected = nil } })) {
            ZStack {
                if let chosen {
                    EntryDetail(app: app, entry: chosen, entries: entries, now: now) { selected = $0 } close: { selected = nil }
                        .id(chosen.id)
                        .transition(.opacity)
                }
            }
            .animation(.easeOut(duration: 0.15), value: selected)
            .inspectorColumnWidth(min: 320, ideal: 340, max: 560)
        }
        .alert(app.log.count == 1 ? "1 verzoek leegmaken?" : "\(app.log.count) verzoeken leegmaken?", isPresented: $clearing) {
            Button("Annuleren", role: .cancel) {}
            Button("Leegmaken", role: .destructive) {
                clearError = nil
                selected = nil
                frozen = nil
                Task {
                    do {
                        try await app.clearLog()
                    } catch {
                        clearError = message(of: error)
                    }
                }
            }
        } message: {
            Text("Alle verzoeken gaan weg, ook die van eerdere keren. Dit komt niet terug. Het dashboard telt door.")
        }
        .task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                if live { now = nowMilliseconds() }
            }
        }
        .onChange(of: app.log) { now = nowMilliseconds() }
        .onAppear {
            // `--pane wait` opens the first call whose change waited for approval, for screenshots of the demo.
            if Launch.firstPane == "wait" {
                selected = entries.first { $0.mcp?.tool == "relatie_toevoegen" && $0.mcp?.outcome == .ok }?.id
            }
            // `--pane answer` opens the longest e-Boekhouden list, whose answer was shortened.
            if Launch.firstPane == "answer" {
                selected = entries.filter { $0.eb?.rows != nil }.max { ($0.eb?.rows ?? 0) < ($1.eb?.rows ?? 0) }?.id
            }
        }
    }

    private var filters: some View {
        // On two lines beside an open call in a narrow window. The last button has room for its longest words from the start, so the
        // lines do not change while it counts.
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 10) {
                pickers
                errorsToggle
                liveButton.frame(minWidth: 170, maxWidth: .infinity, alignment: .trailing)
            }
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 10) { pickers }
                HStack(spacing: 10) {
                    errorsToggle
                    liveButton
                }
            }
        }
        .controlSize(.small)
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
    }

    @ViewBuilder private var pickers: some View {
        Picker("Client", selection: $client) {
            Text("Alle clients").tag(String?.none)
            Divider()
            ForEach(Array(Set(entries.map(\.client))).sorted(), id: \.self) { Text($0).tag(Optional($0)) }
        }
        .labelsHidden()
        .fixedSize()
        Picker("Account", selection: $account) {
            Text("Alle accounts").tag(String?.none)
            Divider()
            ForEach(Array(Set(entries.compactMap(\.account))).sorted(), id: \.self) { Text($0).tag(Optional($0)) }
        }
        .labelsHidden()
        .fixedSize()
    }

    private var errorsToggle: some View {
        Toggle("Alleen fouten", isOn: $errorsOnly)
            .toggleStyle(.button)
            .fixedSize()
    }

    private var liveButton: some View {
        Button {
            withAnimation { frozen = frozen == nil ? app.log : nil }
        } label: {
            if frozen != nil {
                Label(pending > 0 ? "Gepauzeerd · \(pending) nieuw" : "Gepauzeerd", systemImage: "pause.fill")
            } else {
                Label {
                    Text("Live")
                } icon: {
                    Circle().fill(.green).frame(width: 7, height: 7).symbolEffect(.pulse)
                }
            }
        }
        .contentTransition(.opacity)
        .fixedSize()
        .help(frozen == nil ? "Pauzeer de lijst; nieuwe verzoeken worden geteld" : "Toon weer elk nieuw verzoek")
    }

    private var legend: some View {
        Flow(spacing: 14) {
            ForEach(Phase.allCases, id: \.self) { phase in
                Label {
                    Text(phase.label)
                } icon: {
                    RoundedRectangle(cornerRadius: 2).fill(PhaseColor.of(phase)).frame(width: 10, height: 6)
                }
            }
            .fixedSize()
        }
        .font(.caption)
        .foregroundStyle(.secondary)
        .padding(.horizontal, 16)
        .padding(.bottom, 8)
    }

    private var table: some View {
        Table(rows, children: \.children, selection: $selected) {
            TableColumn("Tijd") { row in
                Text(LogTexts.time(row.entry.at)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
            }
            // A call under its tool stands further in, with its time whole.
            .width(min: 98, ideal: 98, max: 110)
            TableColumn("Bron") { row in
                SourceBadge(entry: row.entry)
            }
            .width(min: 44, ideal: 50, max: 64)
            // The tool or path is the row's main content: the one column that takes the room left.
            TableColumn("Tool of pad") { row in
                ToolCell(entry: row.entry, showCalls: source == .all)
            }
            // Room for the longest tool name with its count: a narrow table scrolls sideways instead of cutting names.
            .width(min: 230, ideal: 280)
            TableColumn("Status") { row in
                StatusCell(entry: row.entry)
            }
            // "Wacht op akkoord" whole.
            .width(min: 132, ideal: 136, max: 160)
            TableColumn("Duur") { row in
                DurationCell(entry: row.entry, scale: scale, now: now)
            }
            // The work time with "wacht al 26 min" or "+ 47,3 s gewacht" whole, and the bar.
            .width(min: 176, ideal: 184, max: 240)
            TableColumn("Grootte") { row in
                Text(ApprovalTexts.size(row.entry.bytes)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
            .width(min: 46, ideal: 50, max: 80)
            TableColumn("Wie") { row in
                WhoCell(entry: row.entry)
            }
            .width(min: 46, ideal: 50, max: 70)
        }
        .animation(.easeOut(duration: 0.2), value: rows.map(\.id))
    }

    private func clearFilters() {
        search = ""
        client = nil
        account = nil
        errorsOnly = false
    }
}

enum PhaseColor {
    static func of(_ phase: Phase) -> AnyShapeStyle {
        switch phase {
        case .prep: AnyShapeStyle(.tint)
        case .wait: AnyShapeStyle(.orange)
        case .exec: AnyShapeStyle(.green)
        }
    }
}

/// MCP in purple; an e-Boekhouden call by its method on the accent colour.
private struct SourceBadge: View {
    let entry: LogEntry

    var body: some View {
        switch entry {
        case .mcp:
            Text("MCP")
                .font(.system(size: 10, weight: .semibold))
                .statusText(.mcp)
                .padding(.horizontal, 6).padding(.vertical, 2)
                .background(.purple.opacity(0.13), in: .rect(cornerRadius: 4))
        case .eb(let call):
            Text(call.method)
                .font(.system(size: 10, weight: .semibold, design: .monospaced))
                .statusText(.info)
                .padding(.horizontal, 6).padding(.vertical, 2)
                .background(.blue.opacity(0.12), in: .rect(cornerRadius: 4))
        }
    }
}

private struct ToolCell: View {
    let entry: LogEntry
    let showCalls: Bool

    var body: some View { content }

    @ViewBuilder private var content: some View {
        switch entry {
        case .mcp(let call):
            HStack(spacing: 8) {
                Text(call.tool).font(.callout.monospaced().weight(.semibold)).lineLimit(1).layoutPriority(2).help(call.tool)
                // The arguments give way first.
                Text(Json.isEmpty(call.argsJson) ? "" : Json.line(call.argsJson))
                    .font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .layoutPriority(-1)
                if showCalls {
                    // Only the count: the tool name keeps the room, the tooltip says what it counts.
                    Text("\(call.calls.count)")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 6).padding(.vertical, 1)
                        .background(.fill.tertiary, in: .capsule)
                        // Its own size always: squeezed, the number vanished and left an empty capsule.
                        .fixedSize()
                        .layoutPriority(3)
                        .help(LogTexts.calls(call.calls.count))
                }
            }
        case .eb(let call):
            Text(call.path).font(.callout.monospaced()).lineLimit(1).truncationMode(.middle).help(call.path)
        }
    }
}

private struct StatusCell: View {
    let entry: LogEntry

    var body: some View {
        let bad = LogTexts.isError(entry)
        let refused = entry.mcp?.outcome == .refused
        HStack(spacing: 5) {
            // The colours of the legend: blue while it works, orange while it waits for a yes. Green only once it went well.
            Circle().fill(bad ? Color.red : LogTexts.waits(entry) ? .orange : LogTexts.runs(entry) ? .blue : .green).frame(width: 6, height: 6)
            Text(LogTexts.status(entry)).lineLimit(1)
                .statusText(refused ? .warn : bad ? .bad : nil)
        }
        .font(.callout)
        .help(LogTexts.status(entry))
    }
}

/// The work time, the wait beside it, and a bar on the shared scale: a call that waited shows its three parts.
private struct DurationCell: View {
    let entry: LogEntry
    let scale: UInt64
    let now: UInt64

    var body: some View {
        let work = LogTexts.work(entry, now: now)
        let parts = LogTexts.segments(entry, scale: scale, now: now)
        let note = LogTexts.waitNote(entry, now: now)
        return HStack(spacing: 6) {
            Text(LogTexts.duration(work)).font(.caption.monospacedDigit()).lineLimit(1).fixedSize()
            if !note.isEmpty {
                Text(note).font(.caption2).foregroundStyle(.secondary).lineLimit(1).layoutPriority(1)
            }
            Spacer(minLength: 0)
            GeometryReader { geometry in
                HStack(spacing: 1) {
                    if parts.isEmpty {
                        Capsule()
                            .fill(work >= 1000 ? AnyShapeStyle(.orange) : AnyShapeStyle(.tint))
                            .frame(width: geometry.size.width * max(0.04, min(1, Double(work) / Double(max(1, scale)))))
                    } else {
                        ForEach(parts, id: \.phase) { part in
                            Rectangle().fill(PhaseColor.of(part.phase).opacity(part.phase == .wait ? 0.55 : 1))
                                .frame(width: max(1, geometry.size.width * part.width / 100 - 1))
                        }
                    }
                    Spacer(minLength: 0)
                }
                .clipShape(.capsule)
                .frame(height: 4)
                .frame(maxHeight: .infinity)
            }
            // The bar gives way to a long wait: "wacht al 1 u 26 min" says more than its last points.
            .frame(minWidth: 12, idealWidth: 44, maxWidth: 44)
            .frame(height: 10)
            .background(alignment: .center) { Capsule().fill(.fill.tertiary).frame(height: 4) }
        }
        .help(LogTexts.durationTitle(entry, now: now))
    }
}

private struct WhoCell: View {
    let entry: LogEntry

    var body: some View {
        HStack(spacing: 3) {
            Tag(text: LogTexts.initials(entry.client), accent: false)
            if let account = entry.account {
                Tag(text: LogTexts.initials(account), accent: true)
            }
        }
        .help(entry.account.map { "\(entry.client) · \($0)" } ?? entry.client)
    }

    private struct Tag: View {
        let text: String
        let accent: Bool

        var body: some View {
            Text(text)
                .font(.system(size: 9, weight: .semibold))
                .frame(width: 20, height: 16)
                .statusText(accent ? .info : .plain)
                .background(accent ? AnyShapeStyle(.blue.opacity(0.12)) : AnyShapeStyle(.fill.tertiary), in: .rect(cornerRadius: 4))
        }
    }
}

// MARK: - The detail

/// One call in full: its facts, the course of a wait for approval, and what went over the wire.
private struct EntryDetail: View {
    let app: AppModel
    let entry: LogEntry
    let entries: [LogEntry]
    let now: UInt64
    let select: (UInt64) -> Void
    let close: () -> Void
    @State private var answer: WaitAnswer?
    /// The entry with its bodies (the result the client got, e-Boekhouden's answer): the list leaves them out.
    @State private var full: LogEntry?

    /// The e-Boekhouden calls of an MCP call, in time order.
    private var calls: [EbCall] {
        guard let call = entry.mcp else { return [] }
        return entries.compactMap(\.eb).filter { $0.parent == call.id }.sorted { $0.at < $1.at }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header.padding(16)
            Divider()
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    if let error = entry.error {
                        Note(text: error, tone: .bad)
                    }
                    switch entry {
                    case .mcp(let call): mcp(call)
                    case .eb(let call): eb(call)
                    }
                }
                .padding(16)
                .frame(maxWidth: .infinity, alignment: .leading)
                // The result and the answer come with the full entry: they fade in instead of jumping in.
                .animation(.easeOut(duration: 0.2), value: full)
            }
        }
        .task(id: "\(entry.id) \(entry.mcp?.waitEndedAt ?? 0)") { readAnswer() }
        // Read again when this entry changes and whenever the log moves (`RequestsView.vue` reads on every change), so a
        // call that goes from waiting to refused or done shows its new result.
        .task(id: entry) { await readFull() }
        .onChange(of: app.log) { Task { await readFull() } }
    }

    private func readFull() async {
        let core = app.core
        let id = entry.id
        full = await Task.detached { core.logGet(id: id) }.value
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                SourceBadge(entry: entry)
                Text(entry.mcp?.tool ?? entry.eb?.path ?? "")
                    .font(.headline.monospaced()).lineLimit(2).textSelection(.enabled)
                Spacer(minLength: 0)
                Button("Details sluiten", systemImage: "xmark", action: close)
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    .help("Sluiten")
            }
            FlowChips(entry: entry, phases: entry.mcp.flatMap { LogTexts.phases($0, now: now) }, now: now)
            if let call = entry.eb, let parentId = call.parent, let parent = entries.first(where: { $0.id == parentId })?.mcp {
                Button { select(parent.id) } label: {
                    let index = (parent.calls.firstIndex(of: call.id) ?? 0) + 1
                    Text("Door **\(parent.tool)** van \(parent.client), aanroep \(index) van \(parent.calls.count)")
                }
                .buttonStyle(.link)
            }
        }
    }

    @ViewBuilder private func mcp(_ call: McpCall) -> some View {
        if let p = LogTexts.phases(call, now: now) {
            WaitView(phases: p, steps: LogTexts.steps(call, calls: calls, answer: answer, now: now), select: select)
            if let proposal = call.proposal {
                Button("Bekijk voorstel op Akkoord") {
                    app.openApproval = proposal
                    app.screen = .approvals
                }
                .controlSize(.small)
            }
        }
        JsonBlock(title: "Argumenten", json: call.argsJson)
        if !calls.isEmpty {
            Waterfall(parent: call, calls: calls, now: now, select: select)
        }
        if let result = full?.mcp?.resultJson ?? call.resultJson, !Json.isEmpty(result) {
            JsonBlock(title: "Resultaat, zoals de client het kreeg", json: result)
                .transition(.opacity)
        }
    }

    @ViewBuilder private func eb(_ call: EbCall) -> some View {
        if !call.query.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                SectionLabel("Query")
                Pairs(pairs: call.query.map { ($0.key, $0.value.isEmpty ? "(leeg)" : $0.value) })
            }
        }
        VStack(alignment: .leading, spacing: 6) {
            SectionLabel("Headers")
            Pairs(pairs: call.headers.map { ($0.key, $0.value) })
        }
        let answered = full?.eb ?? call
        if let response = answered.responseJson, !Json.isEmpty(response) {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 6) {
                    SectionLabel("Antwoord")
                    if let rows = answered.rows { Chip(text: rows == 1 ? "1 rij" : "\(rows) rijen") }
                    if answered.truncated { Chip(text: "ingekort") }
                }
                JsonBlock(title: "", json: response)
            }
            .transition(.opacity)
        }
    }

    /// How the proposal of this call was answered, from its record on Akkoord, once its wait has ended.
    private func readAnswer() {
        guard let call = entry.mcp, call.waitEndedAt != nil, let proposal = call.proposal else {
            answer = nil
            return
        }
        // The record may have left the history (it keeps the last 2000): the log's own outcome names the answer then.
        answer = (try? app.core.approvalGet(id: proposal)).flatMap { WaitAnswer(record: $0.record) }
    }
}

private struct FlowChips: View {
    let entry: LogEntry
    let phases: Phases?
    let now: UInt64

    var body: some View {
        let bad = LogTexts.isError(entry)
        Flow(spacing: 4) {
            Chip(text: LogTexts.status(entry), tone: bad ? .bad : LogTexts.waits(entry) ? .warn : LogTexts.runs(entry) ? .info : .ok)
            Chip(text: LogTexts.duration(LogTexts.work(entry, now: now)))
                .help(phases != nil ? "Aan het werk, zonder het wachten op akkoord" : "")
            Chip(text: ApprovalTexts.size(entry.bytes))
            Chip(text: entry.client)
            if let account = entry.account { Chip(text: account, tone: .info) }
            Chip(text: LogTexts.time(entry.at))
            if !entry.version.isEmpty {
                Chip(text: "App-versie \(entry.version)").help("De versie van EB MCP die dit verzoek vastlegde")
            }
        }
    }
}

/// The course of a call that waited for approval: three figures, a bar in proportion and its steps.
private struct WaitView: View {
    let phases: Phases
    let steps: [Step]
    let select: (UInt64) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 0) {
                figure("Aan het werk", LogTexts.duration(phases.workMs))
                figure("Gewacht", phases.waiting ? LogTexts.waitingFor(phases.waitMs) : LogTexts.waited(phases.waitMs))
                figure("Totaal", LogTexts.long(phases.totalMs))
            }
            GeometryReader { geometry in
                HStack(spacing: 2) {
                    ForEach(LogTexts.proportions(phases), id: \.phase) { part in
                        Rectangle().fill(PhaseColor.of(part.phase).opacity(part.phase == .wait ? 0.55 : 1))
                            .frame(width: max(2, geometry.size.width * part.width / 100 - 2))
                    }
                }
                .clipShape(.capsule)
            }
            .frame(height: 8)
            .accessibilityLabel("Voorbereiden \(LogTexts.duration(phases.prepMs)), wachten \(LogTexts.waited(phases.waitMs)), uitvoeren \(LogTexts.duration(phases.execMs))")
            VStack(alignment: .leading, spacing: 10) {
                ForEach(steps) { step in
                    StepRow(step: step, select: select)
                        .transition(Motion.slide(.top))
                }
            }
            .animation(.easeOut(duration: 0.2), value: steps.map(\.key))
        }
    }

    private func figure(_ title: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).font(.caption).foregroundStyle(.secondary)
            Text(value).font(.title3.weight(.semibold).monospacedDigit()).contentTransition(.numericText())
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct StepRow: View {
    let step: Step
    let select: (UInt64) -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Circle().fill(color).frame(width: 8, height: 8).padding(.top, 4)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Text(step.title).fontWeight(.medium)
                    if let chip = step.chip { Chip(text: chip) }
                    Spacer()
                    Text(step.value).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                }
                if let note = step.note {
                    Text(note).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                }
                ForEach(step.calls, id: \.id) { call in
                    Button { select(call.id) } label: {
                        HStack(spacing: 6) {
                            Text(call.method).font(.caption.monospaced().weight(.semibold))
                            Text(call.path).font(.caption.monospaced()).lineLimit(1).truncationMode(.middle)
                            Spacer()
                            Text(LogTexts.status(.eb(call: call))).font(.caption)
                                .foregroundStyle(LogTexts.isError(.eb(call: call)) ? AnyShapeStyle(StatusColor.bad.color) : AnyShapeStyle(.secondary))
                            Text(LogTexts.duration(call.durationMs)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                        }
                        .padding(.horizontal, 8).padding(.vertical, 4)
                        .contentShape(.rect)
                    }
                    .buttonStyle(RowButtonStyle())
                    .help(call.path)
                }
            }
        }
        .font(.callout)
    }

    private var color: AnyShapeStyle {
        switch step.tone {
        case .prep: PhaseColor.of(.prep)
        case .wait: PhaseColor.of(.wait)
        case .exec: PhaseColor.of(.exec)
        case .ok: AnyShapeStyle(.green)
        case .bad: AnyShapeStyle(.red)
        case .off: AnyShapeStyle(.secondary)
        }
    }
}

/// The e-Boekhouden calls of an MCP call on its work time, a wait for approval taken out.
private struct Waterfall: View {
    let parent: McpCall
    let calls: [EbCall]
    let now: UInt64
    let select: (UInt64) -> Void

    var body: some View {
        let total = max(1, ([LogTexts.work(.mcp(call: parent), now: now)] + calls.map { LogTexts.workOffset(parent, at: $0.at) + $0.durationMs }).max() ?? 1)
        VStack(alignment: .leading, spacing: 4) {
            SectionLabel("Naar e-Boekhouden · \(LogTexts.calls(calls.count)), \(LogTexts.duration(LogTexts.work(.mcp(call: parent), now: now)))")
            ForEach(calls, id: \.id) { call in
                Button { select(call.id) } label: {
                    HStack(spacing: 8) {
                        Text(call.path).font(.caption.monospaced()).lineLimit(1).truncationMode(.middle)
                            .frame(width: 150, alignment: .leading)
                        GeometryReader { geometry in
                            let left = Double(LogTexts.workOffset(parent, at: call.at)) / Double(total)
                            let width = max(0.02, Double(call.durationMs) / Double(total))
                            Capsule()
                                .fill(LogTexts.isError(.eb(call: call)) ? AnyShapeStyle(.red) : AnyShapeStyle(.tint))
                                .frame(width: geometry.size.width * width, height: 6)
                                .offset(x: geometry.size.width * left)
                                .frame(maxHeight: .infinity)
                        }
                        .frame(height: 14)
                        Text(LogTexts.duration(call.durationMs)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                            .frame(width: 56, alignment: .trailing)
                    }
                    .padding(.horizontal, 6).padding(.vertical, 3)
                    .contentShape(.rect)
                }
                .buttonStyle(RowButtonStyle())
                .help(call.path)
            }
        }
    }
}

/// Key and value in monospace; a hidden value says so.
private struct Pairs: View {
    let pairs: [(String, String)]

    var body: some View {
        Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 12, verticalSpacing: 4) {
            ForEach(Array(pairs.enumerated()), id: \.offset) { _, pair in
                GridRow {
                    Text(pair.0).foregroundStyle(.secondary)
                    HStack(spacing: 6) {
                        Text(pair.1).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                        if pair.1.hasPrefix("••") { Chip(text: "verborgen") }
                    }
                }
            }
        }
        .font(.caption.monospaced())
    }
}

/// A row that is a button: a soft fill under the pointer, faded in.
struct RowButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        Hovering { hover in
            configuration.label
                .background(
                    RoundedRectangle(cornerRadius: 6)
                        .fill(.fill.secondary)
                        .opacity(configuration.isPressed ? 1 : hover ? 0.6 : 0)
                )
        }
    }
}
