/// At which version of a proposal the remark in the box "Terug naar" was begun, so that the box can say that another one stands there now.
public struct RemarkAge: Equatable, Sendable {
    private var began: UInt64?

    public init() {}

    /// The box opens, over this version. Again while it is open, in the statement sheet or back in the queue, changes nothing.
    public mutating func open(at revision: UInt64) { began = began ?? revision }

    public mutating func close() { began = nil }

    /// The user changed something in the statement sheet himself. That goes along with his remark, and makes it no older.
    public mutating func ownChange(from: UInt64, to: UInt64) {
        if began == from { began = to }
    }

    /// Another version stands there. As long as nothing was typed there is no remark that could be about the one before.
    public mutating func another(_ revision: UInt64, typed: Bool) {
        if began != nil, !typed { began = revision }
    }

    public func isOld(at revision: UInt64) -> Bool { began.map { $0 < revision } ?? false }
}
