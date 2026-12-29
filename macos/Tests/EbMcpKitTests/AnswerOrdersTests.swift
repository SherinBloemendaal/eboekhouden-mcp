import Foundation
import Testing

@testable import EbMcpKit

/// Each yes that the core takes is for the proposal, and the version, that stood on the screen when the button went down.
///
/// Thousands of random orders over the real `AnswerGate` and `PressLog`. Around it stands a model of the rest: the core, that changes on its own and
/// answers late; the app, whose copy follows the core some time later; the screen, that shows a state some time after it changed; a main
/// loop that can hang for seconds, with what waited done in any order after it; and somebody who clicks, holds, types and changes things.
/// What was on the screen when a button went down is noted by the model (`pictures`) and never asked of the gate. The buttons are never
/// dim here: the gate alone has to say no.
@Suite struct AnswerOrdersTests {
    private static let orders: ClosedRange<UInt64> = 1...4000

    @Test func everyYesIsForWhatStoodOnTheScreen() {
        var sum = Outcome()
        for seed in Self.orders {
            let order = Order(seed: seed)
            let outcome = order.run()
            sum.add(outcome)
            guard outcome.wrong.isEmpty, outcome.lost.isEmpty else {
                Issue.record("order \(seed)\n\((outcome.wrong + outcome.lost).joined(separator: "\n"))\n\(order.told())")
                return
            }
        }
        // A gate that refuses everything passes nothing.
        #expect(sum.taken > 2000 && sum.refused > 2000, "\(sum)")
        #expect(sum.takenOf.count == Place.allCases.count, "a yes on the page, on the sheet and on the question: \(sum)")
    }

    /// What the app has to give the gate. With each of these done another way, orders fall that hold in the test above.
    @Test(arguments: Glue.Fault.allCases) func theGateHasToBeToldTheTruth(_ fault: Glue.Fault) {
        #expect(Self.orders.contains { !Order(seed: $0, glue: Glue(fault: fault)).run().wrong.isEmpty })
    }
}

/// How the app tells the gate what happened.
struct Glue {
    enum Fault: CaseIterable {
        /// A press that is handled more than two seconds after it was made counts as one of now.
        case lateIsNow
        /// A change made here opens the answers at once, also when what was there before it stood there only just.
        case ownNeedsNoWait
        /// The key that went down last counts, and not the one that was let go.
        case anyKey
        /// The second and third click of a row count from when they went down themselves.
        case eachClickIsNew
        /// What changes while the window is hidden counts as seen.
        case hiddenIsSeen
    }

    var fault: Fault?
}

enum Place: CaseIterable { case page, sheet, question }

struct Outcome: CustomStringConvertible {
    var presses = 0, taken = 0, refused = 0, tooLate = 0
    /// Presses on what stood there for long: none of these may be refused.
    var sure = 0
    var takenOf: [Place: Int] = [:]
    /// A yes the core took for something else than what stood there, or for what had only just come.
    var wrong: [String] = []
    /// A press on what stood there for long, that was refused all the same.
    var lost: [String] = []

    mutating func add(_ other: Outcome) {
        presses += other.presses
        taken += other.taken
        refused += other.refused
        tooLate += other.tooLate
        sure += other.sure
        takenOf.merge(other.takenOf, uniquingKeysWith: +)
        wrong += other.wrong
        lost += other.lost
    }

    var description: String {
        "\(presses) presses, \(taken) yeses taken by the core (\(takenOf[.page] ?? 0) page, \(takenOf[.sheet] ?? 0) sheet, \(takenOf[.question] ?? 0) question), \(refused) refused by the gate, \(tooLate) refused by the core, \(sure) that had to get through"
    }
}

/// The same numbers for the same seed, everywhere.
struct Dice: RandomNumberGenerator {
    var state: UInt64
    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        return z ^ (z >> 31)
    }

    mutating func time(_ range: ClosedRange<Double>) -> Double { .random(in: range, using: &self) }
    mutating func one<T>(_ of: [T]) -> T { of.randomElement(using: &self)! }
}

/// One order of events, the same each time it is run.
final class Order {
    typealias Shown = AnswerGate.Shown

    enum Act {
        case comes, changes, leaves, hangs(Double)
        case mouse(down: Bool), key(Key, down: Bool, again: Bool), voiceOver
        case opensSheet, closesSheet, edits, asksAll, cancels, chooses
        /// The window goes out of sight, and comes back.
        case hides, returns
        /// A click on something else, that brings it back: in this app or outside it.
        case clicksElsewhere(heard: Bool)
    }
    /// Return answers only the question of Alles goedkeuren, when it goes down. Space presses the button that has the focus, when it comes up.
    enum Key { case enter, space, letter }

    static let doubleClick = 0.5
    /// From the drawing of a state until the screen has it, as measured on a Mac.
    static let light = 0.03

    private let seed: UInt64
    private let glue: Glue
    private let telling: Bool
    private var dice: Dice
    private var acts: [(at: Double, act: Act)] = []

    init(seed: UInt64, glue: Glue = Glue(), telling: Bool = false) {
        (self.seed, self.glue, self.telling) = (seed, glue, telling)
        dice = Dice(state: seed)
        write()
    }

    // MARK: What happens, written before it begins

    private func write() {
        var at = 0.0
        for _ in 0..<Int.random(in: 1...4, using: &dice) { acts.append((0, .comes)) }
        for _ in 0..<Int.random(in: 5...14, using: &dice) {
            at += dice.one([0.02, 0.15, 0.4, 0.8, 1.2, 3]) * dice.time(0.5...1.5)
            switch Int.random(in: 0..<23, using: &dice) {
            case 0: acts.append((at, .comes))
            case 1, 2: acts.append((at, .changes))
            case 3: acts.append((at, .leaves))
            case 4, 5: acts.append((at, .hangs(dice.one([0.3, 1, 2.6, 4]))))
            case 6...9: clicks(1, &at)
            case 10, 11: clicks(2, &at)
            case 12: clicks(3, &at)
            case 13: tap(.enter, held: dice.one([0.05, 0.1, 1.5]), &at)
            case 14: tap(.space, held: dice.one([0.05, 0.1, 1.5]), &at)
            case 15: acts.append((at, .voiceOver))
            case 16:
                acts.append((at, .opensSheet))
                at += dice.time(0.5...1.5)
                changesHere(&at)
            case 17: changesHere(&at)
            case 18: acts.append((at, dice.one([.closesSheet, .cancels])))
            case 19: acts.append((at, .asksAll))
            case 20, 21:
                acts.append((at, .hides))
                if dice.one([true, false]) { acts.append((at + dice.time(0...0.3), .changes)) }
                at += dice.time(0.3...1.5)
                let byClick = dice.one([true, false])
                if byClick { acts.append((at, .clicksElsewhere(heard: dice.one([true, false])))) }
                acts.append((at + (byClick ? dice.time(0...0.1) : 0), .returns))
                at += dice.time(0.05...0.5)
                clicks(dice.one([1, 2]), &at)
            default: acts.append((at, .chooses))
            }
        }
        // In the order of time, and what was written first goes first.
        acts = acts.enumerated().sorted { ($0.element.at, $0.offset) < ($1.element.at, $1.offset) }.map(\.element)
    }

    /// A change made on the sheet. Now and then somebody else makes one just before, or in the same moment, and the next press comes soon.
    private func changesHere(_ at: inout Double) {
        switch dice.one([0, 1, 2]) {
        case 0: acts.append((at, .edits))
        case 1:
            acts.append((at, .edits))
            acts.append((at + dice.time(0...0.2), .changes))
            at += dice.time(0.2...0.7)
            clicks(1, &at)
        default:
            acts.append((at, .changes))
            acts.append((at + dice.time(0.1...0.4), .edits))
            at += dice.time(0.4...0.8)
            clicks(1, &at)
        }
    }

    private func clicks(_ count: Int, _ at: inout Double) {
        for number in 1...count {
            let held = count == 1 ? dice.one([0.05, 0.1, 1, 2.5]) : 0.05
            acts.append((at, .mouse(down: true)))
            acts.append((at + held, .mouse(down: false)))
            at += number < count ? dice.time(0.08...Self.doubleClick) : held
        }
    }

    private func tap(_ key: Key, held: Double, _ at: inout Double) {
        // Now and then it went down in another program, and only its repeating is heard here.
        if held <= 0.5 || dice.one([true, true, false]) { acts.append((at, .key(key, down: true, again: false))) }
        // The Mac repeats the last key that went down, and not when somebody set it off.
        if held > 0.5, dice.one([true, false]) {
            for turn in 0..<10 { acts.append((at + 0.5 + 0.09 * Double(turn), .key(key, down: true, again: true))) }
        } else if held > 0.5 {
            acts.append((at + held - 0.06, .key(.letter, down: true, again: false)))
            acts.append((at + held - 0.03, .key(.letter, down: false, again: false)))
        }
        at += held
        acts.append((at, .key(key, down: false, again: false)))
    }

    // MARK: The clock, and a main loop that does one thing at a time

    private var now = 0.0
    private var waiting: [(at: Double, number: Int, main: Bool, work: () -> Void)] = []
    private var number = 0
    private var busyUntil = 0.0

    private func later(_ after: ClosedRange<Double>, main: Bool, _ work: @escaping () -> Void) {
        number += 1
        waiting.append((now + dice.time(after), number, main, work))
    }

    func run() -> Outcome {
        for (at, act) in acts { later(at...at, main: false) { [unowned self] in happen(act) } }
        while let next = waiting.indices.min(by: { (waiting[$0].at, waiting[$0].number) < (waiting[$1].at, waiting[$1].number) }) {
            var job = waiting.remove(at: next)
            now = max(now, job.at)
            if job.main, busyUntil > now {
                // All that waited comes after it, in any order.
                job.at = busyUntil + dice.time(0...0.01)
                waiting.append(job)
            } else {
                job.work()
            }
        }
        return outcome
    }

    private var story: [String] = []
    private func tell(_ what: @autoclosure () -> String) {
        if telling { story.append(String(format: "%7.3f  ", now) + what()) }
    }

    /// The same order once more, with what happened in it.
    func told() -> String {
        let again = Order(seed: seed, glue: glue, telling: true)
        _ = again.run()
        return again.story.joined(separator: "\n")
    }

    private func happen(_ act: Act) {
        switch act {
        case .comes:
            ids += 1
            core.append(Shown(id: ids, revision: 1))
            tell("core: \(name(core.last)) comes")
            follow()
        case .changes:
            // Mostly the one that is looked at.
            let front = dice.one([true, true, false]) ? core.firstIndex { $0.id == checking ?? chosen } : nil
            guard let at = front ?? core.indices.randomElement(using: &dice) else { return }
            core[at] = Shown(id: core[at].id, revision: core[at].revision + 1)
            tell("core: it is \(name(core[at])) now")
            follow()
        case .leaves:
            guard let at = core.indices.randomElement(using: &dice) else { return }
            let gone = core.remove(at: at)
            tell("core: \(name(gone)) leaves")
            follow()
        case .hangs(let long):
            later(0...0, main: true) { [unowned self] in
                tell("the main loop hangs for \(long) s")
                busyUntil = now + long
            }
        case .hides, .returns, .clicksElsewhere:
            // The app does it, so not while its main loop hangs. (Another program can come over it then: that is not in here.)
            events.append((now, act))
            later(0...0.002, main: true) { [unowned self] in handle() }
        // A window that is out of sight gets no press.
        case .mouse(down: true) where isOut, .key(_, down: true, again: _) where isOut, .voiceOver where isOut: break
        case .mouse, .key, .voiceOver:
            events.append((now, act))
            tell("made: \(act), on the screen \(pictures.last.map { "\($0.what)" } ?? "nothing")")
            later(0...0.002, main: true) { [unowned self] in handle() }
        default: later(0...0.002, main: true) { [unowned self] in tell("\(act)"); move(act) }
        }
    }

    // MARK: The core

    private var core: [Shown] = []
    private var ids: UInt64 = 0
    private var outcome = Outcome()

    /// The app hears of it some time later.
    private func follow() {
        later(0...0.2, main: true) { [unowned self] in reload() }
    }

    /// A yes on its way to the core. It takes one for the version that waits, and no other.
    private func send(_ what: [Shown], _ press: Made) {
        later(0.001...0.3, main: false) { [unowned self] in
            var any = false
            for one in what {
                guard let at = core.firstIndex(of: one) else { continue }
                core.remove(at: at)
                any = true
            }
            guard any else {
                outcome.tooLate += 1
                tell("core: no, \(what.map(name)) does not wait")
                return follow()
            }
            outcome.taken += 1
            outcome.takenOf[press.place, default: 0] += 1
            tell("core: YES to \(what.map(name))")
            if let why = isWrong(what, press) { outcome.wrong.append(String(format: "The yes to %@ of the press at %.3f: %@", "\(what.map(name))", press.down, why)) }
            follow()
        }
    }

    // MARK: The app

    private var copy: [Shown] = []
    private var chosen: UInt64?
    private var pageGate = AnswerGate(), sheetGate = AnswerGate(), questionGate = AnswerGate()
    /// The statement whose sheet is open, and the version the sheet has read.
    private var checking: UInt64?
    private var view: Shown?
    private var reading: Shown?
    private var saving = false
    private var asked: [Shown]?
    private var isCovered = false
    /// The version the last change on the sheet made, if any.
    private var own: Shown?
    private var wasHidden = false
    /// Each version a change on the sheet made: what it was made on, and whether the answers were open then.
    private var madeHere: [Shown: (base: Shown, opened: Bool)] = [:]

    private var proposal: Shown? { copy.first { $0.id == chosen } }
    private var onSheet: Shown? { view.flatMap { view in copy.contains { $0.id == view.id && AnswerGate.isWhole(sheet: view.revision, queue: $0.revision, own: own?.revision) } ? view : nil } }

    private func reload() {
        let before = copy.map(\.id)
        copy = core
        chosen = ApprovalTexts.follow(before: before, next: copy.map(\.id), current: chosen)
        if let checking, !copy.contains(where: { $0.id == checking }) { closeSheet() }
        changed()
    }

    private func closeSheet() { (checking, view, reading, saving) = (nil, nil, nil, false) }

    private func changed() {
        if let checking, !saving, onSheet == nil, let new = copy.first(where: { $0.id == checking }), reading != new {
            reading = new
            later(0.001...0.15, main: false) { [unowned self] in
                let found = core.first { $0.id == checking }
                later(0...0.01, main: true) { [unowned self] in
                    guard self.checking == checking, reading == new, !saving, let found else { return }
                    view = found
                    reading = nil
                    changed()
                }
            }
        }
        later(0...0.05, main: true) { [unowned self] in draw() }
    }

    private func move(_ act: Act) {
        switch act {
        case .chooses where checking == nil && asked == nil: chosen = copy.randomElement(using: &dice)?.id ?? chosen
        case .opensSheet where checking == nil && asked == nil:
            checking = chosen
            sheetGate = AnswerGate()
            turn += 1
        case .closesSheet: closeSheet()
        case .asksAll where checking == nil && asked == nil && !copy.isEmpty:
            asked = copy
            questionGate = AnswerGate()
            turn += 1
        case .cancels: asked = nil
        case .edits: edit()
        default: return
        }
        changed()
    }

    private func edit() {
        guard !saving, let base = onSheet else { return }
        saving = true
        let sheet = checking
        let opened = sheetGate.shown == base && sheetGate.isOpen(at: now)
        later(0.001...0.2, main: false) { [unowned self] in
            var made: Shown?
            if let at = core.firstIndex(of: base) {
                core[at] = Shown(id: base.id, revision: base.revision + 1)
                made = core[at]
                madeHere[core[at]] = (base, opened)
                tell("core: the change made here makes it \(name(made))")
                follow()
            }
            later(0...0.02, main: true) { [unowned self] in
                guard checking == sheet, saving else { return }
                if let made { (view, own) = (made, made) }
                saving = false
                reload()
            }
        }
    }

    // MARK: The screen

    /// What is really drawn: the page, or what lies over it.
    struct Picture: Equatable {
        var place: Place
        var what: [Shown]
        /// Which sheet or question it is: one that is opened again is another one.
        var turn = 0
    }
    private var turn = 0
    private var pictures: [(at: Double, what: Picture)] = []
    private var rendered: Picture?
    private var drawn = Picture(place: .page, what: [])
    private var isOut = false
    private var lit = 0.0

    private func draw() {
        defer { if !isOut { wasHidden = false } }
        // The page is there under a sheet as well, and its gate follows it.
        if pageGate.show(proposal) { see(.page, proposal) }
        let covers = checking != nil || asked != nil
        if isCovered, !covers {
            pageGate.cover()
            see(.page, proposal)
        }
        isCovered = covers
        // While a change made here is on its way, the queue can be a step ahead of the sheet.
        if checking != nil, onSheet != nil || !saving {
            let isOwn = onSheet != nil && own == onSheet
            if sheetGate.show(onSheet, own: isOwn), isOwn, glue.fault == .ownNeedsNoWait, let own {
                sheetGate.cover()
                sheetGate.seen(own, at: now, wait: 0)
            }
            if sheetGate.opens == nil { see(.sheet, onSheet) }
        }
        if asked != nil, questionGate.show(Shown(id: 0, revision: 0)) { see(.question, Shown(id: 0, revision: 0)) }
        if !isOut, wasHidden {
            if pageGate.opens == nil, !covers { see(.page, proposal) }
            if asked != nil, questionGate.opens == nil { see(.question, Shown(id: 0, revision: 0)) }
        }
        // A sheet that has something else to read shows what it had.
        let next = asked.map { Picture(place: .question, what: $0, turn: turn) }
            ?? checking.map { _ in Picture(place: .sheet, what: view.map { [$0] } ?? [], turn: turn) }
            ?? Picture(place: .page, what: proposal.map { [$0] } ?? [])
        guard next != rendered else { return }
        rendered = next
        lit = max(lit, now + dice.time(0...Self.light))
        later((lit - now)...(lit - now), main: false) { [unowned self] in
            drawn = next
            guard !isOut else { return }
            pictures.append((now, next))
            tell("screen: \(next.place) \(next.what.map(name))")
        }
    }

    /// It was drawn, and the gate hears of it in one of the next turns of the main loop.
    private func see(_ place: Place, _ what: Shown?) {
        guard let what else { return }
        let wait = AnswerGate.wait(doubleClick: Self.doubleClick)
        later(0.001...0.02, main: true) { [unowned self] in
            guard !isOut || glue.fault == .hiddenIsSeen else { return }
            switch place {
            case .page: pageGate.seen(what, at: now, wait: wait)
            case .sheet: sheetGate.seen(what, at: now, wait: wait)
            case .question: questionGate.seen(what, at: now, wait: wait)
            }
        }
    }

    // MARK: Somebody who presses

    struct Made {
        var place: Place
        var down: Double
        /// A key that was held until it repeated.
        var held: Bool
    }
    private var events: [(at: Double, act: Act)] = []
    private var log = PressLog()
    private var lastEvent: PressLog.Event?
    private var lastMade = -Double.infinity
    /// `down`: of the first click in a row.
    private var pointer: (down: Double, on: Place)?
    private var lastClick = (at: -Double.infinity, count: 0)
    private var keys: [Key: (down: Double, held: Bool, on: Place)] = [:]

    private var top: Place { asked != nil ? .question : checking != nil ? .sheet : .page }

    /// Events are handled in the order they were made in, however late.
    private func handle() {
        guard !events.isEmpty else { return }
        let (made, act) = events.removeFirst()
        defer { if case .voiceOver = act {} else { lastMade = made } }
        if let event = event(act, at: made) {
            log.heard(event)
            // Now and then AppKit gives a click that brings a window to the front twice.
            if case .pointerDown(let at, 2) = event, dice.one([true, false]) { log.heard(.pointerDown(at: at, clicks: 1)) }
            lastEvent = event
            later(0...0.01, main: true) { [unowned self] in log.idle(last: lastEvent, at: now) }
        }
        switch act {
        case .mouse(down: true): pointer = (lastClick.count > 1 ? pointer?.down ?? made : made, top)
        case .mouse(down: false):
            guard let pointer, pointer.on == top else { return }
            answer(made: made, truly: pointer.down)
        case .key(let key, down: true, let again):
            if again { keys[key] = (keys[key]?.down ?? made, true, keys[key]?.on ?? top) } else { keys[key] = (made, false, top) }
            if key == .enter, top == .question { press(with: key, made: made) }
        case .key(.space, down: false, _):
            if top != .question { press(with: .space, made: made) }
        case .voiceOver: answer(made: made, truly: now, byEvent: false)
        case .clicksElsewhere(let heard):
            lastClick = (made, 1)
            pointer = (made, top)
            if heard { log.heard(.pointerDown(at: made, clicks: 1)) }
        case .hides, .returns:
            if case .hides = act { isOut = true } else { isOut = false }
            if isOut, glue.fault != .hiddenIsSeen {
                wasHidden = true
                pageGate.hide(at: now)
                sheetGate.hide(at: now)
                questionGate.hide(at: now)
            }
            // Back again it shows at once what was drawn last.
            let next = isOut ? Picture(place: .page, what: []) : drawn
            pictures.append((now, next))
            tell("\(act), on the screen \(next.what.map(name))")
            changed()
        default: break
        }
    }

    private func event(_ act: Act, at made: Double) -> PressLog.Event? {
        switch act {
        case .mouse(down: true):
            lastClick = (made, made - lastClick.at <= Self.doubleClick ? lastClick.count + 1 : 1)
            return .pointerDown(at: made, clicks: glue.fault == .eachClickIsNew ? 1 : lastClick.count)
        case .mouse(down: false): return .pointerUp(at: made)
        case .key(let key, let down, let again):
            let code: UInt16 = glue.fault == .anyKey ? 0 : [.enter: 36, .space: 49, .letter: 0][key]!
            return down ? .keyDown(code, at: made, again: again) : .keyUp(code, at: made)
        default: return nil
        }
    }

    private func press(with key: Key, made: Double) {
        guard let own = keys[key], own.on == top else { return }
        answer(made: made, truly: own.down, held: own.held)
    }

    /// The button acts. `truly`: when it went down.
    private func answer(made: Double, truly: Double, held: Bool = false, byEvent: Bool = true) {
        guard let rendered, rendered.place == top, !rendered.what.isEmpty else { return }
        // It asks for what the state of the app says at this moment, that can be a step ahead of what was drawn.
        let state: [Shown] = switch top {
        case .page: proposal.map { [$0] } ?? []
        case .sheet: onSheet.map { [$0] } ?? []
        case .question: asked ?? []
        }
        guard !state.isEmpty else { return }
        let press = glue.fault == .lateIsNow && now - made > 2 ? .other(at: now) : log.press(last: lastEvent, at: now)
        let (gate, what) = switch top {
        case .page: (pageGate, state[0])
        case .sheet: (sheetGate, state[0])
        case .question: (questionGate, Shown(id: 0, revision: 0))
        }
        outcome.presses += 1
        // Nothing came over it in between. And soon after an event VoiceOver can be taken for that one.
        let isSure = !held && pictures.last.map { $0.at <= truly } ?? false && (top == .page || pictures.last { $0.at <= truly }?.what.turn == turn) && (byEvent || now - lastMade > 0.5 && busyUntil < lastMade) && gate.shown == what && stood(state, top, at: truly).map { since in
            truly - since > AnswerGate.wait(doubleClick: Self.doubleClick) + 0.3 && busyUntil < since
        } ?? false
        if isSure { outcome.sure += 1 }
        guard gate.takes(what, press) else {
            outcome.refused += 1
            tell("gate: no to \(state.map(name)), pressed at \(String(format: "%.3f", truly))")
            if isSure { outcome.lost.append(String(format: "The press at %.3f on %@ was refused, and it stood there for long", truly, "\(state.map(name))")) }
            return
        }
        tell("gate: yes to \(state.map(name)), pressed at \(String(format: "%.3f", truly))")
        send(state, Made(place: top, down: truly, held: held))
    }

    // MARK: The truth

    /// Since when this stood on the screen, at that moment. Nothing: something else stood there.
    private func stood(_ what: [Shown], _ place: Place, at moment: Double) -> Double? {
        guard let last = pictures.lastIndex(where: { $0.at <= moment }), pictures[last].what.place == place, pictures[last].what.what == what else { return nil }
        return pictures[last].at
    }

    private func isWrong(_ what: [Shown], _ press: Made) -> String? {
        if press.held { return "a key that is held until it repeats is no answer" }
        // What he changed himself was not on the screen for the blink the screen needs, and he knows what it is.
        let mine = press.place == .sheet ? madeHere[what[0]] : nil
        guard let since = stood(what, press.place, at: press.down) ?? (mine == nil ? nil : stood(what, press.place, at: press.down + Self.light)) else {
            let there = pictures.last { $0.at <= press.down }.map { "\($0.what.place) \($0.what.what.map(name))" } ?? "nothing"
            return "\(there) stood on the screen"
        }
        // Of a change made here it counts from when what it was made on stood there.
        var from = since
        var base = mine?.base
        while let one = base, let before = pictures.last(where: { $0.what.place == .sheet && $0.what.what == [one] && $0.at < from }) {
            from = before.at
            base = madeHere[one]?.base
        }
        // Or he had seen it, and it was only out of sight for a while.
        let known = [what] + sequence(first: mine?.base, next: { $0.map { self.madeHere[$0]?.base } }).prefix { $0 != nil }.map { [$0!] }
        for at in pictures.indices.reversed() where pictures[at].at <= press.down && !pictures[at].what.what.isEmpty {
            guard pictures[at].what.place == press.place, known.contains(pictures[at].what.what) else { break }
            let end = pictures.indices.contains(at + 1) ? min(pictures[at + 1].at, press.down) : press.down
            if end - pictures[at].at > Self.doubleClick { return nil }
        }
        return press.down - from > Self.doubleClick ? nil : String(format: "it stood there for %.3f s, no longer than a double click takes", press.down - from)
    }

    private func name(_ one: Shown?) -> String { one.map { "\($0.id)v\($0.revision)" } ?? "nothing" }
}
