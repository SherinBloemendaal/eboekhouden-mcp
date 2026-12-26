import Charts
import EbMcpKit
import SwiftUI

/// Dashboard: the traffic between the AI clients, EB MCP and e-Boekhouden.
struct DashboardView: View {
    /// The brake: e-Boekhouden calls per minute per account.
    static let limit: UInt32 = 60

    let app: AppModel
    @State private var stats: Stats?
    @State private var period: Period = .today
    /// The chart: the period's hours or days, or the last hour minute by minute against the brake.
    @State private var live = false
    @State private var hover: Int?
    @State private var loadedAt = nowMilliseconds()

    private var total: UInt32 { stats.map { $0.mcp + $0.eb } ?? 0 }
    /// The room for the cards, which stand below each other in a narrow window.
    @State private var width: CGFloat = 0
    /// Nothing was ever counted: a fresh EB MCP says so on its first screen, whatever the period.
    @State private var isEmpty = false

    var body: some View {
        ZStack {
            if let stats {
                if isEmpty {
                    ContentUnavailableView {
                        Label("Nog geen aanroepen", systemImage: "chart.bar")
                    } description: {
                        Text("Zodra een AI-client EB MCP gebruikt, zie je hier het verkeer: aanroepen per minuut, duur per endpoint, fouten en data. EB MCP bewaart het, ook na een herstart of update. Geteld vanaf \(StatsTexts.since(ms: stats.startedAt)).")
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    page(stats)
                }
            }
        }
        .navigationTitle("Dashboard")
        .toolbar {
            // Nothing to switch between before the first call, as in the Vue app.
            if !isEmpty {
                ToolbarItem(placement: .principal) {
                    Picker("Periode", selection: $period) {
                        ForEach(Period.allCases, id: \.self) { Text($0.label).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .fixedSize()
                }
            }
        }
        .onChange(of: period, initial: true) {
            hover = nil
            load()
        }
        .task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(10))
                load()
            }
        }
        .task(id: app.log.first?.id) {
            try? await Task.sleep(for: .seconds(1))
            load()
        }
    }

    private func load() {
        loadedAt = nowMilliseconds()
        let read = app.core.stats(since: StatsTexts.since(period, now: loadedAt))
        stats = read
        isEmpty = StatsTexts.isEmpty(read) && (period == .all || StatsTexts.isEmpty(app.core.stats(since: nil)))
    }

    private func page(_ stats: Stats) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                if let text = StatsTexts.incomplete(stats, period: period, now: loadedAt) {
                    Note(text: text, tone: .info)
                }
                if let failing = StatsTexts.failing(stats) {
                    Note(text: "\(failing.path) faalt vaak. \(failing.errors) van \(failing.count) aanroepen gaven een fout. Mogelijk is e-Boekhouden aangepast of traag.", tone: .warn) {
                        Button("Naar de verzoeken") { app.screen = .requests }
                    }
                    .transition(.opacity)
                }
                tiles(stats)
                Columns(beside: width >= 700) {
                    chartCard(stats)
                } side: {
                    BarList(title: "MCP per client", items: stats.clients.map { ($0.name, "\(Words.number($0.eb)) naar e-Boekhouden", $0.count) }, style: .purple)
                    BarList(title: "Naar e-Boekhouden per account", items: stats.accounts.map { ($0.name, nil, $0.count) }, style: .tint)
                }
                // The table needs more than the chart: below this its first column, the name, would have no room left.
                Columns(beside: width >= 780) {
                    EndpointsCard(stats: stats)
                } side: {
                    BarList(title: "Top tools", items: stats.tools.prefix(10).map { ($0.name, nil, $0.count) }, style: .purple, mono: true)
                    StatusesCard(statuses: stats.statuses)
                }
            }
            // 16 at the sides, as the banners above it.
            .padding(.horizontal, 16)
            .padding(.vertical, 20)
        }
        // Of the view it scrolls in: the cards themselves can be wider than that for a moment while the window shrinks.
        .onGeometryChange(for: CGFloat.self, of: \.size.width) { width = $0 - 32 }
        .animation(.easeOut(duration: 0.2), value: StatsTexts.failing(stats)?.path)
    }

    // MARK: Tiles

    private func tiles(_ stats: Stats) -> some View {
        let minutes = StatsTexts.minuteBars(stats.minutes, now: loadedAt)
        let current = minutes.last
        let recentErrors = minutes.suffix(10).reduce(0) { $0 + $1.errors }
        let rate = total > 0 ? Double(stats.errors) / Double(total) * 100 : 0
        // As many beside each other as fit at 170, and never more than there are: a wide window has no empty place behind them.
        let across = width > 0 ? min(5, max(1, Int((width + 12) / 182))) : 5
        return LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 12), count: across), spacing: 12) {
            Tile(label: "Nu", sub: "e-Boekhouden \(Words.number(current?.eb ?? 0)) · MCP \(Words.number(current?.mcp ?? 0))") {
                HStack(alignment: .lastTextBaseline, spacing: 8) {
                    Text("\((current?.eb ?? 0) + (current?.mcp ?? 0))\(Text("/min").font(.callout).foregroundStyle(.secondary))")
                    Spark(values: minutes.suffix(30).map { Double($0.eb + $0.mcp) })
                        .frame(width: 80, height: 24)
                }
            }
            Tile(label: "Aanroepen", sub: "\(period.words) · MCP \(Words.number(stats.mcp)) · e-Boekhouden \(Words.number(stats.eb))") {
                Text(Words.number(total))
            }
            Tile(label: "Foutpercentage", sub: "\(Words.number(stats.errors)) van \(Words.number(total))\(recentErrors > 0 ? " · \(recentErrors) in de laatste 10 min" : "")", bad: recentErrors >= 3) {
                Text(StatsTexts.percent(rate))
            }
            Tile(label: "Duur e-Boekhouden", sub: "gemiddeld · p95 \(LogTexts.duration(stats.p95Ms))") {
                Text(LogTexts.duration(stats.avgMs))
            }
            Tile(label: "Data", sub: "van e-Boekhouden · \(ApprovalTexts.size(stats.bytesOut)) naar clients") {
                Text(ApprovalTexts.size(stats.bytesIn))
            }
        }
    }

    // MARK: Chart

    private func chartCard(_ stats: Stats) -> some View {
        let bars = live
            ? StatsTexts.minuteBars(stats.minutes, now: loadedAt)
            : period == .today ? StatsTexts.hourBars(stats.hours, now: loadedAt) : StatsTexts.dayBars(stats.hours, now: loadedAt)
        let top = StatsTexts.top(peak: bars.map(\.total).max() ?? 0, live: live, limit: Self.limit)
        let title = live ? "Aanroepen per minuut" : period == .today ? "Aanroepen per uur" : "Aanroepen per dag"
        return GroupBox {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Text(title).font(.headline)
                    Spacer()
                    Picker("Wat de grafiek toont", selection: $live) {
                        Text(period == .today ? "Vandaag" : "7 dagen").tag(false)
                        Text("Laatste uur").tag(true)
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .fixedSize()
                    .controlSize(.small)
                    .onChange(of: live) { hover = nil }
                }
                HStack(spacing: 14) {
                    Swatch(text: "e-Boekhouden", style: AnyShapeStyle(.tint))
                    Swatch(text: "MCP", style: AnyShapeStyle(.purple))
                    Swatch(text: "Fouten", style: AnyShapeStyle(.red))
                    if live {
                        Swatch(text: "Rem \(Self.limit) per minuut per account", style: AnyShapeStyle(.orange)).transition(.opacity)
                    }
                }
                .font(.caption)
                .foregroundStyle(.secondary)
                .animation(.easeOut(duration: 0.2), value: live)
                Chart {
                    ForEach(Array(bars.enumerated()), id: \.element.key) { index, bar in
                        ForEach(Series.allCases, id: \.self) { series in
                            BarMark(x: .value("Moment", index), y: .value("Aanroepen", series.count(bar)))
                                .foregroundStyle(by: .value("Soort", series.label))
                                .opacity(hover == nil || hover == index ? 1 : 0.45)
                        }
                    }
                    if live {
                        RuleMark(y: .value("Rem", Self.limit))
                            .foregroundStyle(.orange)
                            .lineStyle(StrokeStyle(lineWidth: 1, dash: [4, 3]))
                    }
                    if let hover, bars.indices.contains(hover) {
                        let bar = bars[hover]
                        RuleMark(x: .value("Moment", hover))
                            .foregroundStyle(.clear)
                            .annotation(position: .top, spacing: 0, overflowResolution: .init(x: .fit(to: .chart), y: .disabled)) {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(bar.label).fontWeight(.semibold)
                                    Text("e-Boekhouden \(bar.eb) · MCP \(bar.mcp)")
                                    Text("Fouten \(bar.errors)")
                                }
                                .font(.caption)
                                .padding(8)
                                .background(.regularMaterial, in: .rect(cornerRadius: 8))
                                .transition(.opacity)
                            }
                    }
                }
                .chartForegroundStyleScale([
                    Series.eb.label: AnyShapeStyle(.tint),
                    Series.mcp.label: AnyShapeStyle(.purple),
                    Series.errors.label: AnyShapeStyle(.red),
                ])
                .chartLegend(.hidden)
                .chartYScale(domain: 0...Int(top))
                .chartXScale(domain: -0.5...(Double(bars.count) - 0.5))
                .chartXAxis {
                    let values = axisValues(bars)
                    AxisMarks(values: values) { value in
                        let at = value.as(Double.self) ?? 0
                        // The labels on the chart's edges lean inward, so 24:00 is not dropped at the right edge, and the last hour
                        // does not say "…" at both ends.
                        let edges = live || period == .today
                        let anchor: UnitPoint = edges && at == values.first ? .topLeading : edges && at == values.last ? .topTrailing : .top
                        AxisValueLabel(anchor: anchor) { Text(axisLabel(at, bars: bars)) }
                    }
                }
                .chartXSelection(value: $hover)
                .frame(height: 220)
                .animation(.easeOut(duration: 0.25), value: bars.map(\.total))
                // The dimming of the other bars and the tooltip fade, as every hover does.
                .animation(.easeOut(duration: 0.15), value: hover)
                .accessibilityLabel("\(title), \(live ? "het laatste uur" : period.words)")
            }
            .padding(4)
        }
    }

    /// Where the axis has a label. Today's hours are labelled at their edges, so the day runs from 00:00 to 24:00
    /// as in the Vue app; the other views label their bars.
    private func axisValues(_ bars: [Bar]) -> [Double] {
        if live { return [0, Double(bars.count - 1)] }
        if period == .today { return [0, 6, 12, 18, 24].map { Double($0) - 0.5 } }
        return bars.indices.map(Double.init)
    }

    private func axisLabel(_ at: Double, bars: [Bar]) -> String {
        if period == .today, !live { return String(format: "%02d:00", Int((at + 0.5).rounded())) }
        let index = Int(at.rounded())
        guard bars.indices.contains(index) else { return "" }
        if live { return index == 0 ? bars[0].label : "nu" }
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "nl_NL")
        formatter.setLocalizedDateFormatFromTemplate("EEE d")
        return formatter.string(from: Date(timeIntervalSince1970: TimeInterval(bars[index].key) / 1000))
    }

    private enum Series: CaseIterable {
        case eb, mcp, errors

        var label: String {
            switch self {
            case .eb: "e-Boekhouden"
            case .mcp: "MCP"
            case .errors: "Fouten"
            }
        }

        func count(_ bar: Bar) -> Int {
            switch self {
            case .eb: Int(bar.eb)
            case .mcp: Int(bar.mcp)
            case .errors: Int(bar.errors)
            }
        }
    }
}

/// A large card with smaller ones beside it, or below it in a narrow window.
private struct Columns<Main: View, Side: View>: View {
    let beside: Bool
    @ViewBuilder let main: Main
    @ViewBuilder let side: Side

    var body: some View {
        // One layout in two directions and not two trees, so the chart keeps its place while the window is resized.
        let layout = beside ? AnyLayout(HStackLayout(alignment: .top, spacing: 16)) : AnyLayout(VStackLayout(spacing: 16))
        layout {
            main
            VStack(spacing: 16) { side }.frame(width: beside ? 300 : nil)
        }
    }
}

private struct Tile<Value: View>: View {
    let label: String
    let sub: String
    var bad = false
    @ViewBuilder let value: Value

    var body: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 4) {
                Text(label).font(.caption).foregroundStyle(.secondary)
                value
                    .font(.system(size: 24, weight: .semibold).monospacedDigit())
                    .statusText(bad ? .bad : nil)
                    .contentTransition(.numericText())
                // A non-breaking hyphen, so "e-Boekhouden" never wraps after its "e-".
                Text(sub.replacingOccurrences(of: "e-Boekhouden", with: "e\u{2011}Boekhouden"))
                    .font(.caption).foregroundStyle(.secondary).lineLimit(2)
                Spacer(minLength: 0)
            }
            .frame(maxWidth: .infinity, minHeight: 76, alignment: .topLeading)
            .padding(4)
        }
    }
}

/// The last half hour as a line.
private struct Spark: View {
    let values: [Double]

    var body: some View {
        Chart(Array(values.enumerated()), id: \.offset) { index, value in
            LineMark(x: .value("Minuut", index), y: .value("Aanroepen", value))
                .interpolationMethod(.monotone)
                .lineStyle(StrokeStyle(lineWidth: 1.6))
                .foregroundStyle(.tint)
        }
        .chartXAxis(.hidden)
        .chartYAxis(.hidden)
        .chartYScale(domain: 0...max(1, values.max() ?? 1))
        .accessibilityHidden(true)
    }
}

private struct Swatch: View {
    let text: String
    let style: AnyShapeStyle

    var body: some View {
        Label {
            Text(text)
        } icon: {
            RoundedRectangle(cornerRadius: 2).fill(style).frame(width: 10, height: 8)
        }
    }
}

/// In a card without anything to list. There were calls before this period, or the whole screen would say so.
private struct NoCalls: View {
    var body: some View {
        Text("Geen aanroepen in deze periode.").font(.callout).foregroundStyle(.secondary)
    }
}

/// Names with a bar each, the largest filling the track.
private struct BarList: View {
    enum Style { case tint, purple }
    let title: String
    let items: [(name: String, sub: String?, count: UInt32)]
    let style: Style
    var mono = false

    var body: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 8) {
                Text(title).font(.headline)
                if items.isEmpty {
                    NoCalls()
                }
                let most = max(1, items.map(\.count).max() ?? 1)
                // One grid, so every bar starts at the same x: the name column is as wide as the longest name, up to 200,
                // and gives way to a number of more than three signs. That number never runs over its bar.
                let widest = max(120, 200 - 8 * CGFloat(max(0, Words.number(most).count - 3)))
                Grid(alignment: .leading, horizontalSpacing: 8, verticalSpacing: 8) {
                    ForEach(items, id: \.name) { item in
                        GridRow {
                            VStack(alignment: .leading, spacing: 0) {
                                Text(item.name).font(mono ? .callout.monospaced() : .callout).lineLimit(1).truncationMode(.tail)
                                if let sub = item.sub { Text(sub).font(.caption2).foregroundStyle(.secondary).lineLimit(1) }
                            }
                            // Its natural width from 120: the column is as wide as the longest name.
                            .frame(minWidth: 120, maxWidth: widest, alignment: .leading)
                            .fixedSize(horizontal: true, vertical: true)
                            .help(item.name)
                            GeometryReader { geometry in
                                Capsule().fill(.fill.tertiary)
                                    .overlay(alignment: .leading) {
                                        Capsule().fill(style == .purple ? AnyShapeStyle(.purple) : AnyShapeStyle(.tint))
                                            .frame(width: geometry.size.width * max(0.015, Double(item.count) / Double(most)))
                                    }
                            }
                            .frame(height: 6)
                            .frame(minWidth: 40, maxWidth: .infinity)
                            Text(Words.number(item.count)).font(.callout.monospacedDigit())
                                .lineLimit(1).fixedSize().frame(minWidth: 28, alignment: .trailing)
                                .gridColumnAlignment(.trailing)
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(4)
        }
    }
}

private struct EndpointsCard: View {
    let stats: Stats

    var body: some View {
        let scale = Double(max(1000, stats.endpoints.map(\.p95Ms).max() ?? 0))
        let failing = StatsTexts.failing(stats)?.path
        GroupBox {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Per endpoint").font(.headline)
                    HelpTip(text: "Streep = gemiddeld, balk = p95")
                    Spacer()
                }
                Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 6) {
                    GridRow {
                        // The name takes the room left, so the table is as wide as its card.
                        Text("Endpoint").frame(maxWidth: .infinity, alignment: .leading)
                        Text("Aantal").gridColumnAlignment(.trailing)
                        Text("Gem.").gridColumnAlignment(.trailing)
                        Text("p95")
                        Text("Fouten").gridColumnAlignment(.trailing)
                        Text("Data").gridColumnAlignment(.trailing)
                    }
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    Divider().gridCellUnsizedAxes(.horizontal)
                    if stats.endpoints.isEmpty { NoCalls() }
                    ForEach(stats.endpoints, id: \.path) { endpoint in
                        GridRow {
                            Text(endpoint.path).font(.callout.monospaced()).lineLimit(1).truncationMode(.tail).help(endpoint.path)
                                .statusText(failing == endpoint.path ? .bad : nil)
                            Text(Words.number(endpoint.count)).monospacedDigit()
                            Text(LogTexts.duration(endpoint.avgMs)).monospacedDigit()
                            HStack(spacing: 6) {
                                GeometryReader { geometry in
                                    Capsule().fill(.fill.tertiary)
                                        .overlay(alignment: .leading) {
                                            Capsule().fill(endpoint.p95Ms >= 1000 ? AnyShapeStyle(.orange) : AnyShapeStyle(.tint))
                                                .frame(width: geometry.size.width * Double(endpoint.p95Ms) / scale)
                                        }
                                        .overlay(alignment: .leading) {
                                            Rectangle().fill(.primary).frame(width: 2, height: 10)
                                                .offset(x: geometry.size.width * Double(endpoint.avgMs) / scale)
                                        }
                                }
                                .frame(width: 70, height: 6)
                                Text(LogTexts.duration(endpoint.p95Ms)).monospacedDigit().fixedSize()
                            }
                            Text(Words.number(endpoint.errors)).monospacedDigit()
                                .statusText(endpoint.errors > 0 ? .bad : nil)
                            Text(ApprovalTexts.size(endpoint.bytes)).monospacedDigit().foregroundStyle(.secondary)
                        }
                        .font(.callout)
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(4)
        }
    }
}

private struct StatusesCard: View {
    let statuses: [NamedCount]

    var body: some View {
        let sum = Double(max(1, statuses.reduce(0) { $0 + $1.count }))
        GroupBox {
            VStack(alignment: .leading, spacing: 8) {
                Text("Statuscodes").font(.headline)
                if statuses.isEmpty { NoCalls() }
                GeometryReader { geometry in
                    HStack(spacing: 2) {
                        ForEach(statuses, id: \.name) { status in
                            Rectangle().fill(color(status.name))
                                .frame(width: max(2, geometry.size.width * Double(status.count) / sum - 2))
                        }
                    }
                    .clipShape(.capsule)
                }
                .frame(height: statuses.isEmpty ? 0 : 8)
                .accessibilityHidden(true)
                Flow(spacing: 10) {
                    ForEach(statuses, id: \.name) { status in
                        Text("\(Text(status.name).foregroundStyle(.secondary)) \(Text("\(status.count)").fontWeight(.semibold))")
                    }
                }
                .font(.caption)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(4)
        }
    }

    private func color(_ name: String) -> AnyShapeStyle {
        if name.hasPrefix("2") { return AnyShapeStyle(.green) }
        if name == "Geweigerd" { return AnyShapeStyle(.secondary) }
        if name.hasPrefix("4") { return AnyShapeStyle(.orange) }
        return AnyShapeStyle(.red)
    }
}
