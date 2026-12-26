import Foundation

/// What the Dashboard counts: today, the last seven days, or everything since the first call.
public enum Period: String, CaseIterable, Sendable {
    case today, week, all

    public var label: String {
        switch self {
        case .today: "Vandaag"
        case .week: "7 dagen"
        case .all: "Alles"
        }
    }

    public var words: String {
        switch self {
        case .today: "vandaag"
        case .week: "de laatste 7 dagen"
        case .all: "sinds het begin"
        }
    }
}

/// One bar of the chart: an hour, a day or a minute, with its counts.
public struct Bar: Identifiable, Sendable {
    public var key: UInt64
    public var label: String
    public var eb: UInt32
    public var mcp: UInt32
    public var errors: UInt32
    public var id: UInt64 { key }
    public var total: UInt32 { eb + mcp + errors }
}

/// The sums of the Dashboard, as `src/lib/log.ts` and `DashboardView.vue` have them.
public enum StatsTexts {
    static let hour: UInt64 = 3_600_000

    /// Midnight at the start of the day `daysAgo` days before `now`, in the user's own time (ms).
    public static func dayStart(_ now: UInt64, daysAgo: Int = 0) -> UInt64 {
        let calendar = Calendar.current
        let date = Date(timeIntervalSince1970: TimeInterval(now) / 1000)
        let start = calendar.startOfDay(for: date)
        let day = calendar.date(byAdding: .day, value: -daysAgo, to: start) ?? start
        return UInt64(day.timeIntervalSince1970 * 1000)
    }

    /// The hour (since the epoch) a period starts at: today's midnight, the midnight six days before it, or none.
    public static func since(_ period: Period, now: UInt64) -> UInt64? {
        switch period {
        case .all: nil
        case .today: dayStart(now) / hour
        case .week: dayStart(now, daysAgo: 6) / hour
        }
    }

    /// Today's 24 hours, each with its counts; an hour without calls is an empty bar.
    public static func hourBars(_ hours: [StatsBucket], now: UInt64) -> [Bar] {
        let map = Dictionary(hours.map { ($0.at, $0) }, uniquingKeysWith: { a, _ in a })
        let first = dayStart(now) / hour
        return (0..<24).map { i in
            let key = first + UInt64(i)
            let bucket = map[key]
            return Bar(key: key, label: String(format: "%02d:00 tot %02d:00", i, i + 1), eb: bucket?.eb ?? 0, mcp: bucket?.mcp ?? 0, errors: bucket?.errors ?? 0)
        }
    }

    /// The last seven days, today last, each the sum of its hours.
    public static func dayBars(_ hours: [StatsBucket], now: UInt64) -> [Bar] {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "nl_NL")
        formatter.setLocalizedDateFormatFromTemplate("EEEE d MMMM")
        return (0..<7).map { i in
            let start = dayStart(now, daysAgo: 6 - i)
            let end = dayStart(now, daysAgo: 5 - i)
            var bar = Bar(key: start, label: formatter.string(from: Date(timeIntervalSince1970: TimeInterval(start) / 1000)), eb: 0, mcp: 0, errors: 0)
            for bucket in hours where bucket.at * hour >= start && bucket.at * hour < end {
                bar.eb += bucket.eb
                bar.mcp += bucket.mcp
                bar.errors += bucket.errors
            }
            return bar
        }
    }

    /// The last hour minute by minute, empty minutes included, oldest first.
    public static func minuteBars(_ minutes: [StatsBucket], now: UInt64) -> [Bar] {
        let map = Dictionary(minutes.map { ($0.at, $0) }, uniquingKeysWith: { a, _ in a })
        let current = now / 60_000
        return (0..<60).map { i in
            let key = current - 59 + UInt64(i)
            let bucket = map[key]
            return Bar(key: key, label: clock(minute: key), eb: bucket?.eb ?? 0, mcp: bucket?.mcp ?? 0, errors: bucket?.errors ?? 0)
        }
    }

    /// "14:05".
    public static func clock(minute: UInt64) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "nl_NL")
        formatter.dateFormat = "HH:mm"
        return formatter.string(from: Date(timeIntervalSince1970: TimeInterval(minute) * 60))
    }

    /// "10 nov. 14:05": counting can start days before today, so the date is part of it.
    public static func since(ms: UInt64) -> String {
        ApprovalTexts.stamp(ms)
    }

    /// "2,5 %", "0 %".
    public static func percent(_ value: Double) -> String {
        String(format: "%.1f", value).replacingOccurrences(of: ".", with: ",").replacingOccurrences(of: ",0", with: "") + " %"
    }

    /// The top of the chart: above the brake for minutes, a round number above the busiest bar otherwise.
    public static func top(peak: UInt32, live: Bool, limit: UInt32 = 60) -> UInt32 {
        if live { return max(limit + 4, peak) }
        let step = UInt32(pow(10, Double(max(0, Int(floor(log10(Double(max(peak, 4)))))))))
        return max(4, UInt32(ceil(Double(peak) * 1.05 / Double(step))) * step)
    }

    /// Counting per hour began with 0.6.4: a period that starts before the first counted hour misses what came before.
    public static func incomplete(_ stats: Stats, period: Period, now: UInt64) -> String? {
        guard let since = since(period, now: now), stats.startedAt < since * hour else { return nil }
        if let from = stats.hoursFrom, from <= since { return nil }
        guard let from = stats.hoursFrom else {
            return "Per periode telt EB MCP vanaf deze versie; wat eerder was staat alleen onder Alles."
        }
        return "Per periode geteld vanaf \(self.since(ms: from * hour)); wat eerder was staat alleen onder Alles."
    }

    /// Nothing was counted.
    public static func isEmpty(_ stats: Stats) -> Bool { stats.mcp == 0 && stats.eb == 0 }

    /// An endpoint that fails at least three times and in half its calls.
    public static func failing(_ stats: Stats) -> EndpointStats? {
        stats.endpoints.first { $0.errors >= 3 && Double($0.errors) / Double(max(1, $0.count)) >= 0.5 }
    }
}
