import AppKit
import EbMcpKit
import SwiftUI

/// Gives its content whether the pointer is over it, with the change animated, so no hover jumps in.
struct Hovering<Content: View>: View {
    @ViewBuilder let content: (Bool) -> Content
    @State private var hovering = false

    var body: some View {
        content(hovering)
            .onHover { inside in
                withAnimation(.easeOut(duration: 0.15)) { hovering = inside }
            }
    }
}

/// An account's initials in a circle. Grey while it has no session.
struct Avatar: View {
    let label: String
    var size: CGFloat = 30
    var muted = false

    var body: some View {
        Text(Words.initials(label))
            .font(.system(size: size * 0.4, weight: .semibold))
            .foregroundStyle(muted ? AnyShapeStyle(.secondary) : AnyShapeStyle(.white))
            .frame(width: size, height: size)
            .background(muted ? AnyShapeStyle(.fill.secondary) : AnyShapeStyle(.tint), in: .circle)
            .animation(.easeOut(duration: 0.2), value: muted)
            .accessibilityHidden(true)
    }
}

/// A button whose label gives way to a spinner while what it started still runs.
struct BusyLabel: View {
    let title: String
    let busy: Bool
    /// In the toolbar the glass closes tightly around a label of its own: it asks for the room a plain title gets.
    var inToolbar = false

    var body: some View {
        ZStack {
            Text(title).opacity(busy ? 0 : 1)
            ProgressView().controlSize(.mini).opacity(busy ? 1 : 0)
        }
        .padding(.horizontal, inToolbar ? 5 : 0)
        .animation(.easeOut(duration: 0.15), value: busy)
    }
}

/// The app's icon, as the panel's header shows it.
enum AppImages {
    static let icon: NSImage = image("app-icon", size: NSSize(width: 128, height: 128), template: false)

    /// The template picture of the menu bar item for this state (drawn in `src-tauri/icons/tray*.svg`, made by scripts/build-icons.sh), and the frame of the dots.
    static func menubar(_ state: MenubarState, frame: Int) -> NSImage {
        let name = switch state {
        case .stopped: "tray-gestopt"
        case .attention: "tray-aandacht"
        case .signingIn: "tray-inloggen"
        case .busy: "tray-bezig-\(frame % 3 + 1)"
        case .update: "tray-update"
        case .signedIn: "tray-ingelogd"
        case .signedOut: "tray"
        }
        if let known = cache[name] { return known }
        let made = image("\(name)@2x", size: nil, template: true)
        cache[name] = made
        return made
    }

    private static var cache: [String: NSImage] = [:]

    private static func image(_ name: String, size: NSSize?, template: Bool) -> NSImage {
        guard let url = Bundle.module.url(forResource: name, withExtension: "png"), let image = NSImage(contentsOf: url) else {
            return NSImage()
        }
        // The @2x pictures are drawn at half their pixel size.
        if let size { image.size = size } else if let rep = image.representations.first {
            image.size = NSSize(width: CGFloat(rep.pixelsWide) / 2, height: CGFloat(rep.pixelsHigh) / 2)
        }
        image.isTemplate = template
        return image
    }
}

/// A question mark after a title or a label that holds its explanation, so no line of help text stands under it.
/// Hovering shows the text; a click, Space or Return opens it in a popover, for the keyboard and VoiceOver too.
struct HelpTip: View {
    let text: String
    @State private var isShown = false

    var body: some View {
        Button("Uitleg", systemImage: "questionmark.circle") { isShown.toggle() }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            .foregroundStyle(.secondary)
            .help(text)
            .accessibilityHint(text)
            .popover(isPresented: $isShown, arrowEdge: .bottom) {
                Text(text)
                    .font(.callout)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                    .padding(14)
                    .frame(width: 320, alignment: .leading)
            }
    }
}

extension StatusColor {
    /// Light or dark by the window it is in.
    var color: Color {
        let (light, dark) = (light, dark)
        return Color(nsColor: NSColor(name: nil) { appearance in
            let hex = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light
            let channel = { (shift: UInt32) in CGFloat((hex >> shift) & 0xFF) / 255 }
            return NSColor(srgbRed: channel(16), green: channel(8), blue: channel(0), alpha: 1)
        })
    }
}

/// The colour of a status for small text that stands by itself: the system's red, orange and green are made for a surface
/// and hardly show as text. On a chosen row the text takes the row's own colour.
private struct StatusText: ViewModifier {
    let color: StatusColor?
    @Environment(\.backgroundProminence) private var prominence

    func body(content: Content) -> some View {
        content.foregroundStyle(color.map { prominence == .increased ? AnyShapeStyle(.primary) : AnyShapeStyle($0.color) } ?? AnyShapeStyle(.primary))
    }
}

extension View {
    /// Small text in the colour of a status; nil for ordinary text.
    func statusText(_ color: StatusColor?) -> some View { modifier(StatusText(color: color)) }
}

/// Movement for who wants it: with Verminder beweging on, what would slide in only fades in.
enum Motion {
    static var reduced: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }

    static func slide(_ edge: Edge) -> AnyTransition {
        reduced ? .opacity : .move(edge: edge).combined(with: .opacity)
    }
}

/// A small coloured word beside a name: grey, blue, or orange when it warns.
struct Chip: View {
    enum Tone { case plain, info, warn, ok, bad }
    let text: String
    var tone: Tone = .plain
    /// More lines where there is no room for one, for words that are never cut.
    var wraps = false
    @Environment(\.backgroundProminence) private var prominence

    /// The chip of a status: running and sent back in blue, set aside plain.
    init(_ text: String, status: StatusTone) {
        self.text = text
        switch status {
        case .running, .back: tone = .info
        case .ok: tone = .ok
        case .bad: tone = .bad
        case .warn: tone = .warn
        case .off: tone = .plain
        }
    }

    init(text: String, tone: Tone = .plain, wraps: Bool = false) {
        self.text = text
        self.tone = tone
        self.wraps = wraps
    }

    var body: some View {
        Text(text)
            .font(.system(size: 11, weight: .medium))
            .lineLimit(wraps ? nil : 1)
            .fixedSize(horizontal: false, vertical: wraps)
            .foregroundStyle(foreground)
            .padding(.horizontal, 7)
            .padding(.vertical, 2)
            .background(background, in: .rect(cornerRadius: 9))
    }

    private var foreground: AnyShapeStyle {
        // On the accent colour of a row that is chosen the system makes this white.
        guard prominence != .increased else { return AnyShapeStyle(.primary) }
        return switch tone {
        case .plain: AnyShapeStyle(StatusColor.plain.color)
        case .info: AnyShapeStyle(StatusColor.info.color)
        case .warn: AnyShapeStyle(StatusColor.warn.color)
        case .ok: AnyShapeStyle(StatusColor.ok.color)
        case .bad: AnyShapeStyle(StatusColor.bad.color)
        }
    }

    private var background: AnyShapeStyle {
        switch tone {
        case .plain: AnyShapeStyle(.fill.tertiary)
        // Blue and not the accent colour: its text is, and the two have to be read together whatever the user chose.
        case .info: AnyShapeStyle(.blue.opacity(0.12))
        case .warn: AnyShapeStyle(.orange.opacity(0.14))
        case .ok: AnyShapeStyle(.green.opacity(0.14))
        case .bad: AnyShapeStyle(.red.opacity(0.12))
        }
    }
}

/// A status dot: green when on, red when wrong, grey when off, a spinner while something runs.
struct StatusDot: View {
    enum Tone { case on, off, warn, bad, running }
    let tone: Tone

    var body: some View {
        ZStack {
            Circle().fill(color).frame(width: 7, height: 7).opacity(tone == .running ? 0 : 1)
            ProgressView().controlSize(.mini).opacity(tone == .running ? 1 : 0)
        }
        .frame(width: 14, height: 14)
        .animation(.easeOut(duration: 0.15), value: tone)
    }

    private var color: Color {
        switch tone {
        case .on: .green
        case .warn: .orange
        case .bad: .red
        case .off, .running: .secondary.opacity(0.5)
        }
    }
}

/// A coloured note block: what went wrong, what went well, or a warning.
enum NoteTone { case bad, ok, warn, info, off }

struct Note<Actions: View>: View {
    typealias Tone = NoteTone
    let text: String
    var tone: Tone = .bad
    /// In a pane that can be narrower than a note with its button beside it: the button then stands below the text.
    var narrow = false
    @ViewBuilder var actions: Actions

    var body: some View {
        Group {
            if narrow {
                ViewThatFits(in: .horizontal) {
                    row
                    VStack(alignment: .leading, spacing: 8) {
                        words.frame(maxWidth: .infinity, alignment: .leading)
                        actions.controlSize(.small)
                    }
                }
            } else {
                row
            }
        }
        .font(.callout)
        .padding(10)
        .background(color.opacity(0.1), in: .rect(cornerRadius: 8))
    }

    private var row: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            // A floor under the width: the window's minimum size is measured with no width at all, and a text that
            // wraps word by word there grows tall enough to push the whole window out of place.
            words.frame(minWidth: 240, idealWidth: 240, maxWidth: .infinity, alignment: .leading)
            actions.controlSize(.small)
        }
    }

    private var words: some View {
        Label {
            Text(Words.whole(text)).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
        } icon: {
            Image(systemName: symbol).foregroundStyle(color)
        }
    }

    private var symbol: String {
        switch tone {
        case .ok: "checkmark.circle.fill"
        case .info: "info.circle.fill"
        case .off: "minus.circle.fill"
        case .bad, .warn: "exclamationmark.triangle.fill"
        }
    }

    private var color: AnyShapeStyle {
        switch tone {
        case .bad: AnyShapeStyle(.red)
        case .ok: AnyShapeStyle(.green)
        case .warn: AnyShapeStyle(.orange)
        case .info: AnyShapeStyle(.tint)
        case .off: AnyShapeStyle(.secondary)
        }
    }
}

extension Note where Actions == EmptyView {
    init(text: String, tone: Tone = .bad, narrow: Bool = false) {
        self.init(text: text, tone: tone, narrow: narrow) { EmptyView() }
    }
}

extension NoteTone {
    /// The note of a status: sent back reads as information, as on the accent colour.
    init(_ status: StatusTone) {
        switch status {
        case .running, .back: self = .info
        case .ok: self = .ok
        case .bad: self = .bad
        case .warn: self = .warn
        case .off: self = .off
        }
    }
}

/// Lays its children out in rows, starting a new row when the next one does not fit.
struct Flow: Layout {
    var spacing: CGFloat = 4

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = arrange(width: proposal.width ?? .infinity, subviews: subviews)
        let width = rows.map { $0.width }.max() ?? 0
        let height = rows.reduce(0) { $0 + $1.height } + spacing * CGFloat(max(0, rows.count - 1))
        return CGSize(width: proposal.width.map { min($0, width) } ?? width, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in arrange(width: bounds.width, subviews: subviews) {
            var x = bounds.minX
            for index in row.items {
                let size = subviews[index].sizeThatFits(.unspecified)
                subviews[index].place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(size))
                x += size.width + spacing
            }
            y += row.height + spacing
        }
    }

    private func arrange(width: CGFloat, subviews: Subviews) -> [(items: [Int], width: CGFloat, height: CGFloat)] {
        var rows: [(items: [Int], width: CGFloat, height: CGFloat)] = []
        var current: (items: [Int], width: CGFloat, height: CGFloat) = ([], 0, 0)
        for index in subviews.indices {
            let size = subviews[index].sizeThatFits(.unspecified)
            let next = current.items.isEmpty ? size.width : current.width + spacing + size.width
            if next > width, !current.items.isEmpty {
                rows.append(current)
                current = ([index], size.width, size.height)
            } else {
                current = (current.items + [index], next, max(current.height, size.height))
            }
        }
        if !current.items.isEmpty { rows.append(current) }
        return rows
    }
}
