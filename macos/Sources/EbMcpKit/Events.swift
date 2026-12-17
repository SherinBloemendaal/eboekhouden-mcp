import Foundation

/// Hands the core's events to a closure on the main actor. The core calls `onEvent` on one of its own threads.
public final class EventRelay: EventListener, @unchecked Sendable {
    private let handle: @MainActor @Sendable (Event) -> Void

    public init(_ handle: @escaping @MainActor @Sendable (Event) -> Void) {
        self.handle = handle
    }

    public func onEvent(event: Event) {
        Task { @MainActor [handle] in handle(event) }
    }
}
