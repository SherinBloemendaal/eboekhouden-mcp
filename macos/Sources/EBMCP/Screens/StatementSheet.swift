import AppKit
import EbMcpKit
import SwiftUI

/// "Afschrift controleren": the lines of the statement a waiting proposal reads in, checked by the user before
/// anything goes to e-Boekhouden. On the left what e-Boekhouden's own upload screen asks (the account, the columns,
/// the start line, ontdubbelen) and the rules that leave lines out; on the right every line with a tick. Only the
/// ticked lines go out. Every change goes to the core at once, so the proposal in the queue says the same as this
/// sheet.
///
/// The proposal can become another version while the sheet is open. The sheet then reads itself again and says so, and until it did there is
/// no answer to give. An answer is for the version the sheet shows, and never for a later one.
struct StatementSheet: View {
    let app: AppModel
    let proposal: Proposal
    let busy: QueuePane.Busy?
    /// A failed answer, shown here because the sheet covers the queue's own notice.
    @Binding var failure: String?
    /// The box "Terug naar", with what is typed in it: the queue has the same one, so it is open in both or in neither.
    @Binding var returning: Bool
    @Binding var remark: String
    @Binding var age: RemarkAge
    /// The answer, and the version it is for.
    let decide: (Bool, AnswerGate.Shown) -> Void
    /// The remark, and the version it is for.
    let giveBack: (String, AnswerGate.Shown) -> Void
    let close: () -> Void

    @State private var view: StatementView?
    /// Why a change made here was not done, until the next one.
    @State private var error: String?
    /// Why the sheet could not be read, and how often the user asked to try that again.
    @State private var unread: String?
    @State private var tries = 0
    /// The edit on its way to the core: the controls wait, and no second edit starts.
    @State private var saving = false
    /// It became another version under the sheet, by something else than a change made here.
    @State private var changed = false
    /// The version the last change here made.
    @State private var own: UInt64?
    @State private var desk = AnswerDesk()
    @State private var tab: StatementTexts.Tab = .all
    @State private var query = ""
    @State private var adding = false
    @State private var draft = StatementTexts.Draft()
    @State private var start: Int = 1
    @FocusState private var startFocused: Bool
    /// The columns, the search field and the reasons beside the descriptions need this much; in less they stand below.
    @Environment(\.windowSize) private var window
    private static let size = CGSize(width: 1060, height: 680)
    private var narrow: Bool { SheetRoom.width(Self.size.width, in: window) < 1000 }
    /// How many lines are drawn; a long statement grows by a click instead of drawing thousands at once.
    @State private var drawn = StatementTexts.page

    private var client: String { proposal.client }
    private var isRemarkOld: Bool { age.isOld(at: view?.revision ?? proposal.revision) }
    /// What the answers are for: nothing as long as the lines of the sheet and the warnings of the queue are not of one version.
    private var shown: AnswerGate.Shown? {
        guard let view, AnswerGate.isWhole(sheet: view.revision, queue: proposal.revision, own: own) else { return nil }
        return AnswerGate.Shown(id: proposal.id, revision: view.revision)
    }
    /// The version that has to be read: the first, or one that came under the sheet. Nothing while a change made here is on its way,
    /// for that makes a version as well.
    private var reading: Reading? {
        guard !saving, view == nil || shown == nil else { return nil }
        return Reading(revision: proposal.revision, tries: tries)
    }
    private struct Reading: Hashable { let revision: UInt64, tries: Int }

    var body: some View {
        VStack(spacing: 0) {
            header
            Divider()
            ZStack {
                if let view {
                    HStack(spacing: 0) {
                        side(view).frame(width: 300)
                        Divider()
                        main(view)
                    }
                    .transition(.opacity)
                } else if unread != nil {
                    Color.clear.transition(.opacity)
                } else {
                    ProgressView("Afschrift laden…").frame(maxWidth: .infinity, maxHeight: .infinity).transition(.opacity)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .animation(.easeOut(duration: 0.2), value: view == nil)
            Divider()
            // Above the answers, so nothing in the list moves under a click when one comes or goes.
            if let wrong = unread.map({ "Het afschrift is niet gelezen. \($0)" }) ?? error ?? failure {
                Note(text: wrong, tone: .bad) {
                    if unread != nil {
                        Button("Opnieuw proberen") {
                            unread = nil
                            tries += 1
                        }
                    }
                }
                .padding(.horizontal, 20)
                .padding(.vertical, 10)
                Divider()
            }
            if (changed && !(returning && isRemarkOld)) || !ApprovalTexts.warnings(proposal).isEmpty {
                warnings
                Divider()
            }
            footer
        }
        .sheetSize(Self.size)
        // Escape closes the innermost first: the rule adder, then the remark box, then the sheet. The exit command
        // only reaches the sheet while something in it has the focus; the hidden cancel button takes Escape always.
        .onExitCommand(perform: escape)
        .background {
            Button("Sluiten", action: escape)
                .keyboardShortcut(.cancelAction)
                .hidden()
                .accessibilityHidden(true)
        }
        .onChange(of: adding) { _, open in if !open, returning { Task { await ReturnBox.cursorToEnd(of: remark) } } }
        .onChange(of: tab) { drawn = StatementTexts.page }
        .onChange(of: query) { drawn = StatementTexts.page }
        .task(id: reading) { if reading != nil { await read() } }
        .onChange(of: shown, initial: true) { _, now in
            // While a change made here is on its way, the queue can be a step ahead of the sheet. There is no answer then (`shown`).
            guard now != nil || !saving else { return }
            desk.show(now, own: now != nil && now?.revision == own)
        }
        .inSight(for: desk)
    }

    private func read() async {
        do {
            let loaded = try await app.statement(proposal.id)
            guard !Task.isCancelled, !saving else { return }
            if view != nil {
                changed = true
                AccessibilityNotification.Announcement(ApprovalTexts.cameToStand(proposal, before: proposal.shown)).post()
            }
            view = loaded
            // The queue has not heard of this version yet, and what it warns of comes from there.
            if loaded.revision > proposal.revision { app.reload() }
            // What he is typing stays, here and in a rule being made: it only counts once he is done with it.
            if !startFocused { start = Int(loaded.mapping.start) }
            unread = nil
        } catch {
            guard !Task.isCancelled else { return }
            unread = message(of: error)
        }
    }

    /// What the proposal warns of stands on the page behind this sheet, so it is here as well.
    private var warnings: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                // The box of the remark says it itself.
                if changed, !(returning && isRemarkOld) {
                    Text("Dit voorstel is veranderd terwijl je het bekeek. Hierboven staat hoe het nu is.").fontWeight(.semibold)
                }
                WarningLines(proposal: proposal)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 20)
            .padding(.vertical, 10)
        }
        .frame(maxHeight: 120)
        .fixedSize(horizontal: false, vertical: true)
        .background(StatusColor.warn.color.opacity(0.1))
    }

    // MARK: Header and footer

    private func escape() {
        if adding {
            adding = false
        } else if returning {
            withAnimation(.easeOut(duration: 0.2)) { returning = false }
        } else {
            close()
        }
    }

    private var header: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Afschrift controleren").font(.title3.weight(.semibold))
                Text("\(view?.fileName ?? proposal.statement?.fileName ?? "") · \(proposal.account) · voorstel van \(client)")
                    .font(.callout).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
            }
            Spacer()
            Chip(text: "#\(proposal.id)")
            Button("Sluiten", systemImage: "xmark", action: close)
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .help("Sluiten")
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 14)
    }

    private var footer: some View {
        VStack(alignment: .leading, spacing: 12) {
            if returning {
                ReturnBox(client: client, busy: busy == .giveBack, statement: true, remark: $remark, held: adding || saving || shown == nil, desk: desk, changed: isRemarkOld, send: sendBack) {
                    withAnimation(.easeOut(duration: 0.2)) { returning = false }
                }
                .transition(Motion.slide(.bottom))
            }
            HStack(spacing: 8) {
                if let totals = view?.totals {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("\(StatementTexts.lines(totals.included)) \(totals.included == 1 ? "gaat" : "gaan") mee").fontWeight(.semibold)
                        Text(StatementTexts.summary(totals)).font(.callout).foregroundStyle(.secondary)
                    }
                    .contentTransition(.numericText())
                    .animation(.easeOut(duration: 0.2), value: totals.included)
                }
                Spacer()
                Button(role: .destructive) { answer(false) } label: { BusyLabel(title: "Weigeren", busy: busy == .refuse) }
                    .answers(desk, unless: busy != nil || shown == nil)
                Button {
                    guard let shown, desk.takes(shown) else { return }
                    adding = false
                    age.open(at: shown.revision)
                    withAnimation(.easeOut(duration: 0.2)) { returning = true }
                } label: {
                    Label("Terug naar \(client)", systemImage: "arrowshape.turn.up.left")
                }
                .answers(desk, unless: busy != nil || shown == nil || returning)
                Button { answer(true) } label: {
                    BusyLabel(title: "Inlezen (\(view?.totals.included ?? 0))", busy: busy == .approve)
                }
                .buttonStyle(.borderedProminent)
                // As Goedkeuren in the queue: who is writing what has to be done otherwise does not read it in as it is.
                .answers(desk, unless: busy != nil || saving || shown == nil || returning || view?.totals.included == 0)
            }
            .controlSize(.large)
        }
        .padding(16)
    }

    private func sendBack(_ remark: String) {
        guard let shown, desk.takes(shown) else { return }
        error = nil
        giveBack(remark, shown)
    }

    private func answer(_ approve: Bool) {
        guard let shown, desk.takes(shown) else { return }
        error = nil
        decide(approve, shown)
    }

    // MARK: The left side

    private func side(_ view: StatementView) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                VStack(alignment: .leading, spacing: 6) {
                    SectionLabel("Rekening in e-Boekhouden")
                    Picker("Rekening in e-Boekhouden", selection: Binding(
                        get: { view.ledger },
                        set: { edit(.ledger(index: $0)) }
                    )) {
                        ForEach(Array(view.ledgers.enumerated()), id: \.offset) { index, ledger in
                            Text("\(ledger.code) \(ledger.name)").tag(UInt64(index))
                        }
                    }
                    .labelsHidden()
                }

                VStack(alignment: .leading, spacing: 6) {
                    SectionLabel("Kolommen uit het bestand")
                    Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 10, verticalSpacing: 8) {
                        columnRow("Datum", view: view, value: view.mapping.date) { mapping, column in mapping.date = column }
                        columnRow("Omschrijving", view: view, value: view.mapping.description) { mapping, column in mapping.description = column }
                        columnRow("Bedrag", view: view, value: view.mapping.amount) { mapping, column in mapping.amount = column }
                        GridRow {
                            // On two lines, as wide as "Omschrijving": the names of the columns above it need the room, and which
                            // column is read is what is checked here.
                            Text("Starten vanaf regel").foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                                .frame(width: 84, alignment: .leading)
                            TextField("Starten vanaf regel", value: $start, format: .number)
                                .labelsHidden()
                                .textFieldStyle(.roundedBorder)
                                .frame(width: 64)
                                .focused($startFocused)
                                .onSubmit { setStart(view) }
                                // As on a web form: the start line counts once the field is left, not only on Return.
                                .onChange(of: startFocused) { _, focused in if !focused { setStart(view) } }
                        }
                    }
                }

                Toggle(isOn: Binding(get: { view.dedupe }, set: { edit(.dedupe(on: $0)) })) {
                    Text("Ontdubbelen")
                    Text(Words.whole("e-Boekhouden slaat over wat er al staat"))
                }
                .toggleStyle(.switch)
                .controlSize(.small)

                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 6) {
                        SectionLabel("Overslaan")
                        HelpTip(text: StatementTexts.rulesNote(empty: view.empty))
                    }
                    if view.rules.isEmpty {
                        Text("Geen regels: alles wat is aangevinkt gaat mee.").font(.callout).foregroundStyle(.secondary)
                    }
                    ForEach(Array(view.rules.enumerated()), id: \.element.label) { index, rule in
                        RuleRow(rule: rule, client: client, saving: saving) { on in
                            edit(.toggleRule(index: UInt64(index), on: on))
                        } remove: {
                            edit(.removeRule(index: UInt64(index)))
                        }
                        .transition(Motion.slide(.top))
                    }
                    Button {
                        // The box "Terug naar" stays as it is: what is typed in it is not lost, and nothing can be read in meanwhile.
                        draft = StatementTexts.Draft()
                        adding = true
                    } label: {
                        Label("Regel toevoegen", systemImage: "plus")
                    }
                    .controlSize(.small)
                    .popover(isPresented: $adding, arrowEdge: .trailing) {
                        RuleAdder(view: view, draft: $draft, saving: saving, hits: hits(view)) {
                            adding = false
                        } add: { test in
                            edit(.addRule(test: test)) { adding = false }
                        }
                    }
                }
                .animation(.easeOut(duration: 0.2), value: view.rules.map(\.label))
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
            .disabled(saving)
        }
    }

    private func columnRow(
        _ label: String, view: StatementView, value: UInt64, set: @escaping (inout ColumnMapping, UInt64) -> Void
    ) -> some View {
        GridRow {
            Text(label).foregroundStyle(.secondary)
            Picker(label, selection: Binding(
                get: { value },
                set: { column in
                    var mapping = view.mapping
                    set(&mapping, column)
                    edit(.mapping(mapping: mapping))
                }
            )) {
                ForEach(Array(view.header.enumerated()), id: \.offset) { index, name in
                    Text(name.isEmpty ? "Kolom \(index + 1)" : name).tag(UInt64(index))
                }
            }
            .labelsHidden()
        }
    }

    private func setStart(_ view: StatementView) {
        guard start >= 1 else {
            start = Int(view.mapping.start)
            return
        }
        guard UInt64(start) != view.mapping.start else { return }
        var mapping = view.mapping
        mapping.start = UInt64(start)
        edit(.mapping(mapping: mapping))
    }

    // MARK: The lines

    private func main(_ view: StatementView) -> some View {
        let rows = StatementTexts.filter(view.rows, tab: tab, query: query)
        let lit = Set(hits(view).map(\.line))
        let tickable = rows.filter { !StatementTexts.isUnreadable($0) }
        let all = StatementTexts.allState(rows)
        let visible = Array(rows.prefix(drawn))
        return VStack(spacing: 0) {
            // One layout for both, so the search field keeps what is typed in it when the window changes.
            let layout = narrow ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8)) : AnyLayout(HStackLayout(spacing: 10))
            layout {
                HStack(spacing: 10) {
                    MixedCheckbox(state: all, label: "Alle regels in deze lijst") {
                        edit(.tick(lines: tickable.map(\.line), included: all != .on))
                    }
                    // An AppKit view takes all the room it is offered; the box keeps its own size.
                    .fixedSize()
                    .disabled(saving || tickable.isEmpty)
                    .help("Alle regels in deze lijst")
                    Picker("Welke regels", selection: $tab) {
                        ForEach(StatementTexts.Tab.allCases, id: \.self) { tab in
                            Text("\(tab.label) \(StatementTexts.count(view.totals, tab: tab))").tag(tab)
                        }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .fixedSize()
                }
                if !narrow { Spacer() }
                TextField("Zoek in de regels", text: $query)
                    .textFieldStyle(.roundedBorder)
                    .frame(width: narrow ? nil : 220)
            }
            .padding(12)
            if rows.isEmpty {
                ContentUnavailableView("Geen regels voor deze keuze", systemImage: "line.3.horizontal.decrease")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .transition(.opacity)
            } else {
                Table(visible) {
                    TableColumn("") { row in
                        Toggle("Regel \(row.line): \(row.description)", isOn: Binding(
                            get: { row.included },
                            set: { edit(.tick(lines: [row.line], included: $0)) }
                        ))
                        .toggleStyle(.checkbox)
                        .labelsHidden()
                        .disabled(saving || StatementTexts.isUnreadable(row))
                    }
                    .width(22)
                    TableColumn("Regel") { row in
                        Text("\(row.line)").monospacedDigit().foregroundStyle(.secondary)
                    }
                    .width(narrow ? 38 : 44)
                    TableColumn("Datum") { row in
                        Text(StatementTexts.date(row.date)).monospacedDigit()
                            .foregroundStyle(row.included ? .primary : .secondary)
                    }
                    .width(80)
                    TableColumn("Omschrijving") { row in
                        let chip = chip(row, lit: lit.contains(row.line), rules: view.rules)
                        let layout = narrow ? AnyLayout(VStackLayout(alignment: .leading, spacing: 1)) : AnyLayout(HStackLayout(spacing: 6))
                        layout {
                            Text(row.description.isEmpty ? row.cells.joined(separator: " ") : row.description)
                                // The second line is there in any case; without a reason a long description has it.
                                .lineLimit(narrow && chip == nil ? 2 : 1)
                                .strikethrough(!row.included, color: .secondary)
                                .foregroundStyle(row.included ? .primary : .secondary)
                                .help(row.cells.joined(separator: " · "))
                            if let chip { chip.help(chip.text) }
                        }
                        // One height for every row, whatever a tick or a rule being made changes in it: a row that grew or shrank
                        // would bring another line of the bank under the next click.
                        .frame(height: narrow ? 35 : 16, alignment: .leading)
                    }
                    TableColumn("Bedrag €") { row in
                        Text(row.cents.map(StatementTexts.euro) ?? "")
                            .monospacedDigit()
                            .fontWeight(row.included ? .medium : .regular)
                            .foregroundStyle(row.included ? .primary : .secondary)
                            .frame(maxWidth: .infinity, alignment: .trailing)
                    }
                    .width(96)
                }
                // A new table when the columns change: the one that stood there keeps the row heights it had.
                .id(narrow)
                .opacity(saving ? 0.7 : 1)
                .animation(.easeOut(duration: 0.15), value: saving)
                // Under the table, not beside it in a stack: a Table with a sibling in a VStack draws nothing.
                .safeAreaInset(edge: .bottom, spacing: 0) {
                    if let more = StatementTexts.more(shown: drawn, of: rows.count) {
                        Button(more) { drawn += StatementTexts.page }
                            .controlSize(.small)
                            .padding(8)
                            .frame(maxWidth: .infinity)
                            .background(.bar)
                            .transition(.opacity)
                    }
                }
                .transition(.opacity)
            }
        }
        .animation(.easeOut(duration: 0.2), value: rows.isEmpty)
    }

    /// Why a line does not go along, or why it does although a rule leaves it out.
    private func chip(_ row: StatementRow, lit: Bool, rules: [StatementRule]) -> Chip? {
        if lit { return Chip(text: "Valt onder de nieuwe regel", tone: .warn) }
        if let out = row.out {
            return Chip(text: StatementTexts.reason(out, rules: rules), tone: StatementTexts.isUnreadable(row) ? .bad : .plain)
        }
        return row.overruled == nil ? nil : Chip(text: "Zelf aangezet", tone: .info)
    }

    /// The lines the rule being made would leave out: they light up in the list while it is filled in.
    private func hits(_ view: StatementView) -> [StatementRow] {
        guard adding, let test = StatementTexts.test(draft) else { return [] }
        return view.rows.filter { $0.included && StatementTexts.hits(test, $0) }
    }

    private func edit(_ change: StatementEdit, then done: (() -> Void)? = nil) {
        guard !saving, let view else { return }
        guard shown != nil else {
            // Another version waits already, and the sheet is reading it. In the words of the core (SHEET_CHANGED).
            error = "Dit voorstel is intussen veranderd; je wijziging is niet gedaan. Kijk wat er nu staat en doe haar dan opnieuw."
            start = Int(view.mapping.start)
            return
        }
        saving = true
        error = nil
        failure = nil
        Task {
            do {
                let next = try await app.editStatement(proposal.id, revision: view.revision, change)
                own = next.revision
                age.ownChange(from: view.revision, to: next.revision)
                self.view = next
                start = Int(next.mapping.start)
                done?()
            } catch {
                self.error = message(of: error)
                start = Int(view.mapping.start)
            }
            saving = false
        }
    }
}

/// One rule that leaves lines out: on or off, what it leaves out now, and who put it there.
private struct RuleRow: View {
    let rule: StatementRule
    let client: String
    let saving: Bool
    let toggle: (Bool) -> Void
    let remove: () -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Toggle(rule.label, isOn: Binding(get: { rule.on }, set: { toggle($0) }))
                .toggleStyle(.switch)
                .controlSize(.mini)
                .labelsHidden()
            VStack(alignment: .leading, spacing: 3) {
                Text(rule.label).fontWeight(.medium).fixedSize(horizontal: false, vertical: true)
                Text(rule.on ? StatementTexts.lines(rule.count) + (rule.why.map { " · \($0)" } ?? "") : "Staat uit" + (rule.why.map { " · \($0)" } ?? ""))
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                // Under the label, not beside it: a client's name can be as long as the column is wide.
                Chip(text: rule.by == .client ? client : "Jij", tone: rule.by == .client ? .plain : .info)
            }
            Spacer(minLength: 0)
            Button("Regel verwijderen: \(rule.label)", systemImage: "xmark", action: remove)
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .help("Verwijderen")
        }
        .padding(8)
        .background(.fill.quinary, in: .rect(cornerRadius: 8))
        .disabled(saving)
    }
}

/// "Regels overslaan": a new rule, with how many lines it would leave out while it is filled in.
private struct RuleAdder: View {
    let view: StatementView
    @Binding var draft: StatementTexts.Draft
    let saving: Bool
    let hits: [StatementRow]
    let cancel: () -> Void
    let add: (RuleTest) -> Void

    var body: some View {
        let test = StatementTexts.test(draft)
        VStack(alignment: .leading, spacing: 12) {
            Text("Regels overslaan").font(.headline)
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 10, verticalSpacing: 8) {
                GridRow {
                    Text("Waar").foregroundStyle(.secondary)
                    Picker("Waar", selection: $draft.kind) {
                        ForEach(StatementTexts.RuleKind.allCases, id: \.self) { Text($0.label).tag($0) }
                    }
                    .labelsHidden()
                }
                switch draft.kind {
                case .contains:
                    GridRow {
                        Text("Tekst").foregroundStyle(.secondary)
                        TextField("Tekst", text: $draft.text).labelsHidden().textFieldStyle(.roundedBorder)
                    }
                case .until, .from:
                    GridRow {
                        Text("Datum").foregroundStyle(.secondary)
                        OptionalDatePicker(date: $draft.date)
                    }
                case .column:
                    GridRow {
                        Text("Kolom").foregroundStyle(.secondary)
                        Picker("Kolom", selection: $draft.column) {
                            ForEach(Array(view.header.enumerated()), id: \.offset) { index, name in
                                Text(name.isEmpty ? "Kolom \(index + 1)" : name).tag(UInt64(index))
                            }
                        }
                        .labelsHidden()
                    }
                    GridRow {
                        Text("Waarde").foregroundStyle(.secondary)
                        TextField("Waarde", text: $draft.value).labelsHidden().textFieldStyle(.roundedBorder)
                    }
                case .amount:
                    GridRow {
                        Text("Bedrag").foregroundStyle(.secondary)
                        TextField("Bedrag", text: $draft.amount, prompt: Text("-24,00"))
                            .labelsHidden()
                            .textFieldStyle(.roundedBorder)
                            .frame(width: 110)
                    }
                case .incoming, .outgoing, .cancelling:
                    EmptyView()
                }
            }
            Text(StatementTexts.draftNote(draft, test: test, hits: hits))
                .font(.callout)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
                .contentTransition(.numericText())
                .animation(.easeOut(duration: 0.15), value: hits.count)
            HStack {
                Spacer()
                Button("Annuleren", action: cancel)
                Button { if let test { add(test) } } label: { BusyLabel(title: "Voeg toe", busy: saving) }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
                    .disabled(test == nil || saving)
            }
        }
        .padding(16)
        .frame(width: 360)
        .animation(.easeOut(duration: 0.2), value: draft.kind)
    }
}

/// A checkbox that can be on, off or mixed: the select-all over the lines in the list.
private struct MixedCheckbox: NSViewRepresentable {
    let state: StatementTexts.AllState
    let label: String
    let toggle: () -> Void

    func makeNSView(context: Context) -> NSButton {
        let box = NSButton(checkboxWithTitle: "", target: context.coordinator, action: #selector(Coordinator.clicked))
        box.allowsMixedState = true
        // VoiceOver reads the cell of an AppKit button, not the button around it.
        box.cell?.setAccessibilityLabel(label)
        return box
    }

    func updateNSView(_ box: NSButton, context: Context) {
        context.coordinator.toggle = toggle
        // `.disabled` does not reach an AppKit control by itself: it reads the environment.
        box.isEnabled = context.environment.isEnabled
        box.state = switch state {
        case .on: .on
        case .off: .off
        case .mixed: .mixed
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(toggle: toggle) }

    final class Coordinator: NSObject {
        var toggle: () -> Void
        init(toggle: @escaping () -> Void) { self.toggle = toggle }
        @objc func clicked() { toggle() }
    }
}

/// A date that can be empty, as an HTML date input is: "Kies een datum" until a day is picked in the calendar, then
/// that day with a button to empty it again.
private struct OptionalDatePicker: View {
    @Binding var date: Date?
    @State private var picking = false

    private static let format: Date.FormatStyle = .dateTime.day(.twoDigits).month(.twoDigits).year()
        .locale(Locale(identifier: "nl_NL"))

    var body: some View {
        HStack(spacing: 4) {
            Button {
                picking = true
            } label: {
                Label(date.map { $0.formatted(Self.format) } ?? "Kies een datum", systemImage: "calendar")
                    .monospacedDigit()
                    .contentTransition(.opacity)
            }
            .popover(isPresented: $picking, arrowEdge: .bottom) {
                DatePicker("Datum", selection: Binding(get: { date ?? Date() }, set: { date = $0 }), displayedComponents: .date)
                    .labelsHidden()
                    .datePickerStyle(.graphical)
                    .environment(\.locale, Locale(identifier: "nl_NL"))
                    .padding(12)
            }
            if date != nil {
                Button("Datum wissen", systemImage: "xmark.circle.fill") { date = nil }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    .foregroundStyle(.secondary)
                    .help("Datum wissen")
                    .transition(.opacity)
            }
        }
        .animation(.easeOut(duration: 0.15), value: date)
    }
}
