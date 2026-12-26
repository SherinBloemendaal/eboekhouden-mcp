import SwiftUI

/// The room a sheet has. A sheet does not follow its window by itself: one that is larger hangs out of it on every side,
/// and on a small screen its buttons are then below the edge.
enum SheetRoom {
    /// What stays of the window beside the sheet, both sides together, and under it.
    static let beside: CGFloat = 20
    static let under: CGFloat = 10

    static func width(_ wanted: CGFloat, in window: CGSize) -> CGFloat { min(wanted, window.width - beside) }
    static func height(_ wanted: CGFloat, in window: CGSize) -> CGFloat { min(wanted, window.height - under) }
}

private struct WindowSizeKey: EnvironmentKey {
    static let defaultValue = CGSize(width: 1200, height: 760)
}

extension EnvironmentValues {
    /// How large the main window is, without its title bar; its sheets read it as well.
    var windowSize: CGSize {
        get { self[WindowSizeKey.self] }
        set { self[WindowSizeKey.self] = newValue }
    }
}

private struct MeasuresSheetRoom: ViewModifier {
    @State private var size = WindowSizeKey.defaultValue

    func body(content: Content) -> some View {
        content
            .environment(\.windowSize, size)
            .onGeometryChange(for: CGSize.self, of: \.size) { size = $0 }
    }
}

private struct SheetSize: ViewModifier {
    let wanted: CGSize
    @Environment(\.windowSize) private var window

    func body(content: Content) -> some View {
        content.frame(width: SheetRoom.width(wanted.width, in: window), height: SheetRoom.height(wanted.height, in: window))
    }
}

extension View {
    /// Tells the sheets of this window how much room they have.
    func measuresSheetRoom() -> some View { modifier(MeasuresSheetRoom()) }

    /// As large as this, and never larger than its window.
    func sheetSize(_ size: CGSize) -> some View { modifier(SheetSize(wanted: size)) }
}
