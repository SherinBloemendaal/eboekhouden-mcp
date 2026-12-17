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
