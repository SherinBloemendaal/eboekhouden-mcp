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

    var body: some View {
        ZStack {
            Text(title).opacity(busy ? 0 : 1)
            ProgressView().controlSize(.mini).opacity(busy ? 1 : 0)
        }
        .animation(.easeOut(duration: 0.15), value: busy)
    }
}

/// The app's icon, as the panel's header shows it.
enum AppImages {
    static let icon: NSImage = image("app-icon", size: NSSize(width: 128, height: 128), template: false)

    /// The template picture of the menu bar item for this state (`icons/tray*.svg`), and the frame of the dots.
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

/// A small coloured word beside a name: grey, the accent colour, or orange when it warns.
struct Chip: View {
    enum Tone { case plain, info, warn }
    let text: String
    var tone: Tone = .plain

    var body: some View {
        Text(text)
            .font(.system(size: 11, weight: .medium))
            .foregroundStyle(foreground)
            .padding(.horizontal, 7)
            .padding(.vertical, 2)
            .background(background, in: .capsule)
    }

    private var foreground: AnyShapeStyle {
        switch tone {
        case .plain: AnyShapeStyle(.secondary)
        case .info: AnyShapeStyle(.tint)
        case .warn: AnyShapeStyle(.orange)
        }
    }

    private var background: AnyShapeStyle {
        switch tone {
        case .plain: AnyShapeStyle(.fill.tertiary)
        case .info: AnyShapeStyle(.tint.opacity(0.12))
        case .warn: AnyShapeStyle(.orange.opacity(0.14))
        }
    }
}

/// A status dot: green when on, red when wrong, grey when off, a spinner while something runs.
struct StatusDot: View {
    enum Tone { case on, off, bad, running }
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
        case .bad: .red
        case .off, .running: .secondary.opacity(0.5)
        }
    }
}

/// A coloured note block: what went wrong, what went well, or a warning.
struct Note: View {
    enum Tone { case bad, ok, warn }
    let text: String
    var tone: Tone = .bad

    var body: some View {
        Label {
            Text(text).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
        } icon: {
            Image(systemName: tone == .ok ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                .foregroundStyle(color)
        }
        .font(.callout)
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(color.opacity(0.1), in: .rect(cornerRadius: 8))
        .accessibilityAddTraits(tone == .ok ? [] : .isStaticText)
    }

    private var color: Color {
        switch tone {
        case .bad: .red
        case .ok: .green
        case .warn: .orange
        }
    }
}
