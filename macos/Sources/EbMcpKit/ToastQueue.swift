/// Which waiting proposals get a toast: each new one once, newest on top, none while Akkoord itself is open (its
/// list shows them already), and one answered elsewhere takes its toast with it. The proposals of the first read
/// are not news (AppShell.vue in the Vue app).
public struct ToastQueue: Equatable, Sendable {
    /// The proposals that have a toast now, newest first.
    public private(set) var ids: [UInt64] = []
    private var seen: Set<UInt64> = []
    private var primed: Bool

    /// `primed` true treats the first read as news too; the demo uses it to show the stack.
    public init(primed: Bool = false) {
        self.primed = primed
    }

    /// Takes in a read of the queue, oldest first.
    public mutating func update(waiting: [UInt64], onApprovals: Bool) {
        let fresh = waiting.filter { !seen.contains($0) }
        seen.formUnion(fresh)
        guard primed else {
            primed = true
            return
        }
        let kept = ids.filter(waiting.contains)
        ids = onApprovals ? kept : fresh.reversed() + kept
    }

    /// Akkoord opened: its list shows every proposal, so the toasts go.
    public mutating func clear() {
        ids = []
    }

    public mutating func close(_ id: UInt64) {
        ids.removeAll { $0 == id }
    }
}
