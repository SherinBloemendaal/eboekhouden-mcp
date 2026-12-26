import Foundation

public extension LogEntry {
    var id: UInt64 {
        switch self {
        case .mcp(let call): call.id
        case .eb(let call): call.id
        }
    }

    var at: UInt64 {
        switch self {
        case .mcp(let call): call.at
        case .eb(let call): call.at
        }
    }

    var client: String {
        switch self {
        case .mcp(let call): call.client
        case .eb(let call): call.client
        }
    }

    var account: String? {
        switch self {
        case .mcp(let call): call.account
        case .eb(let call): call.account
        }
    }

    var bytes: UInt64 {
        switch self {
        case .mcp(let call): call.bytes
        case .eb(let call): call.bytes
        }
    }

    var version: String {
        switch self {
        case .mcp(let call): call.version
        case .eb(let call): call.version
        }
    }

    var error: String? {
        switch self {
        case .mcp(let call): call.error
        case .eb(let call): call.error
        }
    }

    var mcp: McpCall? {
        if case .mcp(let call) = self { return call }
        return nil
    }

    var eb: EbCall? {
        if case .eb(let call) = self { return call }
        return nil
    }
}

/// The three parts of a call whose change waited for approval: preparing, waiting, making the change.
public enum Phase: CaseIterable, Sendable {
    case prep, wait, exec

    public var label: String {
        switch self {
        case .prep: "Voorbereiden"
        case .wait: "Wacht op akkoord"
        case .exec: "Uitvoeren in e-Boekhouden"
        }
    }
}

public struct Phases: Equatable, Sendable {
    public var prepMs: UInt64
    public var waitMs: UInt64
    public var execMs: UInt64
    public var totalMs: UInt64
    /// What EB MCP itself worked: preparing plus making the change.
    public var workMs: UInt64
    /// The proposal still waits for an answer.
    public var waiting: Bool
}

public struct Segment: Equatable, Sendable {
    public var phase: Phase
    /// A share of the track, 0 to 100.
    public var width: Double
}

/// How the wait of a call ended, as the timeline names it.
public struct WaitAnswer: Equatable, Sendable {
    public enum Kind: Sendable { case approved, refused, lapsed, withdrawn }
    public var decision: Kind
    /// Answered with Alles goedkeuren or Alles weigeren.
    public var bulk: Bool

    public init(decision: Kind, bulk: Bool) {
        self.decision = decision
        self.bulk = bulk
    }

    /// From the proposal's record on Akkoord, once it was answered.
    public init?(record: ApprovalRecord) {
        switch record.decision {
        case .approved: decision = .approved
        case .refused: decision = .refused
        case .lapsed: decision = .lapsed
        case .withdrawn: decision = .withdrawn
        default: return nil
        }
        bulk = record.bulk
    }
}

public struct Step: Identifiable, Sendable {
    public enum Key: String, Sendable { case received, prep, answered, wait, approved, refused, lapsed, withdrawn, exec, done, failed }
    /// The dot's colour: a phase, or how it ended.
    public enum Tone: Sendable { case prep, wait, exec, ok, bad, off }
    public var key: Key
    public var tone: Tone
    public var title: String
    /// A clock time or a duration, right of the title.
    public var value: String
    public var note: String?
    public var chip: String?
    public var calls: [EbCall] = []
    public var id: Key { key }
}

/// A row of Verzoeken: an MCP call with its e-Boekhouden calls under it, or a call on its own.
public struct LogRow: Identifiable, Sendable {
    public var entry: LogEntry
    public var children: [LogRow]?
    public var id: UInt64 { entry.id }

    public init(entry: LogEntry, children: [LogRow]?) {
        self.entry = entry
        self.children = children
    }
}

/// The words and sums of Verzoeken, as `src/lib/log.ts` has them.
public enum LogTexts {
    /// "640 ms", "4,20 s".
    public static func duration(_ ms: UInt64) -> String {
        ms < 1000 ? "\(ms) ms" : String(format: "%.2f s", Double(ms) / 1000).replacingOccurrences(of: ".", with: ",")
    }

    /// "14:05:09.042".
    public static func time(_ ms: UInt64) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "nl_NL")
        formatter.dateFormat = "HH:mm:ss"
        let date = Date(timeIntervalSince1970: TimeInterval(ms) / 1000)
        return "\(formatter.string(from: date)).\(String(format: "%03d", ms % 1000))"
    }

    public static func isError(_ entry: LogEntry) -> Bool {
        switch entry {
        case .mcp(let call): call.outcome == .error || call.outcome == .refused
        case .eb(let call): call.error != nil || call.status >= 400 || call.status == 0
        }
    }

    public static func status(_ entry: LogEntry) -> String {
        switch entry {
        case .mcp(let call):
            switch call.outcome {
            case .running: "Bezig"
            case .waiting: "Wacht op akkoord"
            case .ok: "OK"
            case .error: "Fout"
            case .refused: "Geweigerd"
            }
        case .eb(let call): call.status == 0 ? "Niet verstuurd" : String(call.status)
        }
    }

    /// The phases of an MCP call that waited for approval, up to `now` while it waits or runs; nil when it never waited.
    public static func phases(_ call: McpCall, now: UInt64) -> Phases? {
        guard let started = call.waitStartedAt else { return nil }
        let prep = started > call.at ? started - call.at : 0
        guard let ended = call.waitEndedAt else {
            let wait = now > started ? now - started : 0
            return Phases(prepMs: prep, waitMs: wait, execMs: 0, totalMs: prep + wait, workMs: prep, waiting: true)
        }
        let wait = ended > started ? ended - started : 0
        let span = call.outcome == .running ? (now > call.at ? now - call.at : 0) : call.durationMs
        let total = max(prep + wait, span)
        let exec = total - prep - wait
        return Phases(prepMs: prep, waitMs: wait, execMs: exec, totalMs: total, workMs: prep + exec, waiting: false)
    }

    /// What EB MCP itself worked on an entry: an MCP call without its wait for approval, an e-Boekhouden call as it took.
    public static func work(_ entry: LogEntry, now: UInt64) -> UInt64 {
        switch entry {
        case .eb(let call): call.durationMs
        case .mcp(let call): phases(call, now: now)?.workMs ?? call.durationMs
        }
    }

    /// The phase an e-Boekhouden call of a waiting MCP call belongs to, by its own start against the wait's begin.
    public static func phase(of call: EbCall, in parent: McpCall) -> Phase {
        guard let started = parent.waitStartedAt else { return .prep }
        return call.at <= started ? .prep : .exec
    }

    /// Where a moment lies on an MCP call's work time, from its start with the wait for approval taken out.
    public static func workOffset(_ call: McpCall, at: UInt64) -> UInt64 {
        var offset = Int64(at) - Int64(call.at)
        if let started = call.waitStartedAt, at > started {
            offset -= Int64(min(at, call.waitEndedAt ?? at)) - Int64(started)
        }
        return UInt64(max(0, offset))
    }

    /// How long a wait was: "47,3 s", "4 min 12 s", "1 u 5 min".
    public static func waited(_ ms: UInt64) -> String {
        if ms < 60_000 {
            return String(format: "%.1f s", Double(ms / 100) / 10).replacingOccurrences(of: ".", with: ",")
        }
        let minutes = ms / 60_000
        if minutes < 60 {
            let seconds = (ms % 60_000) / 1000
            return seconds > 0 ? "\(minutes) min \(seconds) s" : "\(minutes) min"
        }
        let rest = minutes % 60
        return rest > 0 ? "\(minutes / 60) u \(rest) min" : "\(minutes / 60) u"
    }

    /// How long a wait has run so far, in steps that do not flicker: "12 s", "4 min", "1 u 5 min".
    public static func waitingFor(_ ms: UInt64) -> String {
        if ms < 60_000 { return "\(ms / 1000) s" }
        let minutes = ms / 60_000
        if minutes < 60 { return "\(minutes) min" }
        let rest = minutes % 60
        return rest > 0 ? "\(minutes / 60) u \(rest) min" : "\(minutes / 60) u"
    }

    /// A length that can run to minutes: "640 ms", "4,20 s", "4 min 12 s".
    public static func long(_ ms: UInt64) -> String {
        ms < 60_000 ? duration(ms) : waited(ms)
    }

    /// The tooltip of a Duur cell: "1,20 s aan het werk, 2 min 3 s gewacht op akkoord", or only the work time.
    public static func durationTitle(_ entry: LogEntry, now: UInt64) -> String {
        let work = duration(self.work(entry, now: now))
        guard let call = entry.mcp, let p = phases(call, now: now) else { return work }
        return "\(work) aan het werk, \(p.waiting ? "wacht al \(waitingFor(p.waitMs))" : "\(waited(p.waitMs)) gewacht") op akkoord"
    }

    /// The change of this call waits for a yes.
    public static func waits(_ entry: LogEntry) -> Bool { entry.mcp?.outcome == .waiting }

    /// This call still works.
    public static func runs(_ entry: LogEntry) -> Bool { entry.mcp?.outcome == .running }

    /// The muted text next to the work time: "+ 47,3 s gewacht", "wacht al 4 min"; empty without a wait.
    public static func waitNote(_ entry: LogEntry, now: UInt64) -> String {
        guard let call = entry.mcp, let p = phases(call, now: now) else { return "" }
        return p.waiting ? "wacht al \(waitingFor(p.waitMs))" : "+ \(waited(p.waitMs)) gewacht"
    }

    /// The parts of the duration bar, as shares of its track; `scale` is the work time that fills the track.
    /// A call that never waited has none: it keeps its one plain bar.
    public static func segments(_ entry: LogEntry, scale: UInt64, now: UInt64) -> [Segment] {
        guard let call = entry.mcp, let p = phases(call, now: now) else { return [] }
        let base = Double(max(1, scale))
        var prep = Double(p.prepMs) / base * 100
        var exec = Double(p.execMs) / base * 100
        // The work keeps the 4% the plain bar has at least, so it never vanishes next to the wait.
        let work = prep + exec
        if work < 4 {
            if work > 0 {
                prep = prep / work * 4
                exec = exec / work * 4
            } else {
                prep = 4
            }
        }
        if prep + exec > 96 {
            let fit = 96 / (prep + exec)
            prep *= fit
            exec *= fit
        }
        let wait = min(100 - prep - exec, max(4, Double(p.waitMs) / base * 100))
        var parts = [Segment(phase: .prep, width: prep), Segment(phase: .wait, width: wait)]
        if exec > 0 { parts.append(Segment(phase: .exec, width: exec)) }
        return parts
    }

    /// The same parts in true proportion to the call's whole span, each at least a sliver.
    public static func proportions(_ p: Phases) -> [Segment] {
        let total = Double(max(1, p.totalMs))
        var raw = [
            Segment(phase: .prep, width: Double(p.prepMs) / total * 100),
            Segment(phase: .wait, width: Double(p.waitMs) / total * 100),
        ]
        if p.execMs > 0 { raw.append(Segment(phase: .exec, width: Double(p.execMs) / total * 100)) }
        let lifted = raw.map { Segment(phase: $0.phase, width: max(1.5, $0.width)) }
        let sum = lifted.reduce(0) { $0 + $1.width }
        return lifted.map { Segment(phase: $0.phase, width: $0.width / sum * 100) }
    }

    /// The steps of an MCP call whose change waited for approval, top to bottom; empty for one that never waited.
    public static func steps(_ call: McpCall, calls: [EbCall], answer: WaitAnswer?, now: UInt64) -> [Step] {
        guard let p = phases(call, now: now), let started = call.waitStartedAt else { return [] }
        let sorted = calls.sorted { $0.at < $1.at }
        var steps = [
            Step(key: .received, tone: .prep, title: "Aanroep ontvangen", value: time(call.at)),
            Step(key: .prep, tone: .prep, title: "Voorbereiden", value: duration(p.prepMs), calls: sorted.filter { phase(of: $0, in: call) == .prep }),
            Step(key: .answered, tone: .wait, title: "Antwoord aan \(call.client)", value: time(started),
                 note: call.proposal.map { "Status wacht, voorstel \($0)" } ?? "Status wacht"),
            Step(key: .wait, tone: .wait, title: "Wacht op akkoord", value: p.waiting ? waitingFor(p.waitMs) : waited(p.waitMs),
                 note: p.waiting ? "wacht nog" : nil, chip: "niet meegeteld"),
        ]
        guard !p.waiting, let ended = call.waitEndedAt else { return steps }
        // Without the record: a call that ended refused right at the end of its wait was never approved. The log's own
        // text says "vervallen" for a proposal that lapsed at a restart, and starts with "Ingetrokken door" for one the
        // AI client took back.
        let unanswered = call.outcome == .refused && p.execMs == 0
        let text = call.error ?? ""
        let fromLog: WaitAnswer.Kind = text.hasPrefix("Ingetrokken door ")
            ? .withdrawn : text.range(of: "vervallen", options: .caseInsensitive) != nil ? .lapsed : .refused
        let decision = answer?.decision ?? (unanswered ? fromLog : .approved)
        switch decision {
        case .refused, .lapsed, .withdrawn:
            let (key, title): (Step.Key, String) = switch decision {
            case .refused: (.refused, "Geweigerd")
            case .lapsed: (.lapsed, "Vervallen")
            default: (.withdrawn, "Ingetrokken")
            }
            let bulk = decision == .refused && answer?.bulk == true ? " · Alles weigeren" : ""
            steps.append(Step(key: key, tone: .off, title: title, value: time(ended) + bulk, note: call.error))
            return steps
        case .approved:
            break
        }
        steps.append(Step(key: .approved, tone: .exec, title: "Goedgekeurd", value: time(ended) + (answer?.bulk == true ? " · Alles goedkeuren" : "")))
        let running = call.outcome == .running
        steps.append(Step(key: .exec, tone: .exec, title: "Uitvoeren", value: duration(p.execMs), note: running ? "bezig" : nil,
                          calls: sorted.filter { phase(of: $0, in: call) == .exec }))
        if running { return steps }
        let end = call.at + p.totalMs
        if call.outcome == .ok {
            steps.append(Step(key: .done, tone: .ok, title: "Klaar", value: time(end), note: "Uitgevoerd in e-Boekhouden"))
        } else {
            steps.append(Step(key: .failed, tone: .bad, title: "Mislukt", value: time(end), note: call.error ?? "e-Boekhouden gaf geen reden"))
        }
        return steps
    }

    /// e-Boekhouden calls in time order under their MCP call; the rest on their own.
    public static func timeline(_ entries: [LogEntry]) -> [LogRow] {
        var byParent: [UInt64: [EbCall]] = [:]
        for case .eb(let call) in entries {
            if let parent = call.parent { byParent[parent, default: []].append(call) }
        }
        let mcpIds = Set(entries.compactMap { $0.mcp?.id })
        return entries.compactMap { entry in
            switch entry {
            case .mcp(let call):
                let children = (byParent[call.id] ?? []).sorted { $0.at < $1.at }.map { LogRow(entry: .eb(call: $0), children: nil) }
                return LogRow(entry: entry, children: children.isEmpty ? nil : children)
            case .eb(let call):
                if let parent = call.parent, mcpIds.contains(parent) { return nil }
                return LogRow(entry: entry, children: nil)
            }
        }
    }

    /// Whether an entry passes the filters: client, account, errors only, and the search on tool, arguments or path.
    public static func matches(_ entry: LogEntry, client: String?, account: String?, errorsOnly: Bool, search: String) -> Bool {
        if let client, entry.client != client { return false }
        if let account, entry.account != account { return false }
        if errorsOnly, !isError(entry) { return false }
        let term = search.trimmingCharacters(in: .whitespaces).lowercased()
        guard !term.isEmpty else { return true }
        let text: String = switch entry {
        case .mcp(let call): "\(call.tool) \(call.argsJson)"
        case .eb(let call): call.path
        }
        return text.lowercased().contains(term)
    }

    /// "1 aanroep", "3 aanroepen".
    public static func calls(_ count: Int) -> String {
        count == 1 ? "1 aanroep" : "\(count) aanroepen"
    }

    /// Two letters for a client or an account: "CL" for Claude, "DK" for De Korenbloem.
    public static func initials(_ text: String?) -> String {
        guard let text, !text.isEmpty else { return "" }
        let words = text.split(whereSeparator: \.isWhitespace).map(String.init)
        let first = words.first?.first.map(String.init) ?? ""
        let second = words.count > 1 ? (words[1].first.map(String.init) ?? "") : (words.first.map { $0.dropFirst().first.map(String.init) ?? "" } ?? "")
        return (first + second).uppercased()
    }
}
