import EbMcpKit
import SwiftUI

/// What lies over every screen of the main window: the startup notice until it is closed, a banner while changes
/// wait (Akkoord itself lists them), and a toast for each new proposal at the top right.
struct Notices: ViewModifier {
    let app: AppModel

    func body(content: Content) -> some View {
        VStack(spacing: 0) {
            // Akkoord and Verzoeken place the banners in their own main column (`Screen.hostsBanners`).
            if !(app.screen ?? .dashboard).hostsBanners { Banners(app: app) }
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                // Over the page, under the banners: 8 points
                // from the top and 16 from the right, so a toast never covers a banner's button.
                .overlay(alignment: .topTrailing) {
                    ToastStack(app: app)
                        .padding(.trailing, 16)
                        .padding(.top, 8)
                }
        }
        // The screen moves with the banner, not only the banner itself.
        .animation(.easeOut(duration: 0.2), value: Banners.key(app))
    }
}

extension Screen {
    /// A screen with an inspector shows the banners at the top of its main column, inside the view that carries the
    /// inspector. Above it, the inspector's split takes its own top edge for the toolbar's and draws the toolbar's
    /// edge effect over the first 52 points of the screen: the filters of Verzoeken were faded under it.
    var hostsBanners: Bool { self == .approvals || self == .requests }
}

/// The startup notice and the banner while changes wait, stacked at the top of a screen.
struct Banners: View {
    let app: AppModel
    /// Beside a panel that opens at the side: in a narrow window a button stands below its text.
    var narrow = false

    private var waiting: Bool { Self.waiting(app) }
    private var updated: Bool { Self.updated(app) }

    /// An update signed accounts out. Not while EB MCP stops: signing in is over then.
    private static func updated(_ app: AppModel) -> Bool { !app.signedOutByUpdate.isEmpty && !app.isQuitting }

    private static func waiting(_ app: AppModel) -> Bool { !app.approvals.isEmpty && app.screen != .approvals }

    /// What decides whether a banner shows: the stack that holds the banners animates on it, so the screen below
    /// moves with the banner instead of jumping.
    static func key(_ app: AppModel) -> String { "\(app.notice ?? "") \(updated(app)) \(waiting(app)) \(app.isQuitting) \(serverDown(app) ?? "")" }

    /// Why no AI client can reach EB MCP now. Koppelen has the same in its own card.
    private static func serverDown(_ app: AppModel) -> String? {
        app.server.running || app.isQuitting || app.screen == .connect ? nil : app.server.error ?? "EB MCP gaf geen reden."
    }

    var body: some View {
        VStack(spacing: 8) {
            // Afsluiten signs every session out first; the alert is gone by then, so the window says it is busy.
            if app.isQuitting {
                Note(text: "Bezig met afsluiten: EB MCP logt alle sessies uit.", tone: .info, narrow: narrow) {
                    ProgressView().controlSize(.small)
                }
                .transition(Motion.slide(.top))
            }
            if let reason = Self.serverDown(app) {
                Note(text: "De MCP-server draait niet, dus geen AI-client kan EB MCP nu bereiken. \(Words.stop(reason))", tone: .bad, narrow: narrow) {
                    Button("Naar Koppelen") { app.screen = .connect }
                }
                .transition(Motion.slide(.top))
            }
            if let notice = app.notice {
                Note(text: notice, tone: .warn, narrow: narrow) {
                    Button("Sluiten") { app.notice = nil }
                }
                .transition(Motion.slide(.top))
            }
            if updated {
                let out = app.accountsOutByUpdate.map(\.account.label)
                Note(text: AfterUpdate.text(version: coreVersion(), out: out, total: app.accounts.count), tone: .info, narrow: narrow) {
                    HStack {
                        Button(AfterUpdate.button(out: out.count, total: app.accounts.count)) { app.signInAfterUpdate() }
                        Button("Sluiten") { app.closeUpdated() }
                    }
                }
                .transition(Motion.slide(.top))
            }
            if waiting {
                Note(text: Words.waiting(app.approvals.count), tone: .info, narrow: narrow) {
                    Button("Bekijken") { app.screen = .approvals }
                }
                .transition(Motion.slide(.top))
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, app.notice != nil || updated || waiting || app.isQuitting || Self.serverDown(app) != nil ? 8 : 0)
        .animation(.easeOut(duration: 0.2), value: app.notice)
        .animation(.easeOut(duration: 0.2), value: updated)
        .animation(.easeOut(duration: 0.2), value: waiting)
        .animation(.easeOut(duration: 0.2), value: app.isQuitting)
        .animation(.easeOut(duration: 0.2), value: Self.serverDown(app))
    }
}

extension View {
    func notices(_ app: AppModel) -> some View { modifier(Notices(app: app)) }
}

/// The toasts, newest on top. Each leaves by itself after 8 seconds; the clock stops while the pointer is on the
/// stack, so nothing leaves while being read. At most three show, the rest as "en N meer".
private struct ToastStack: View {
    let app: AppModel
    @State private var remaining: [UInt64: Duration] = [:]
    @State private var hovering = false
    /// Which toast button has the keyboard focus: each binds itself, so the pause does not hang on how a container
    /// reports the focus of what is inside it.
    @FocusState private var focus: ToastFocus?

    private static let duration: Duration = .seconds(8)
    private static let max = 3

    private var toasts: [Proposal] {
        app.toasts.ids.compactMap { id in app.approvals.first { $0.id == id } }
    }

    var body: some View {
        VStack(alignment: .trailing, spacing: 8) {
            ForEach(toasts.prefix(Self.max)) { proposal in
                ToastView(proposal: proposal, focus: $focus) {
                    app.openApproval = proposal.id
                    app.screen = .approvals
                } close: {
                    app.toasts.close(proposal.id)
                }
                .transition(Motion.slide(.trailing))
            }
            if toasts.count > Self.max {
                Text("en \(toasts.count - Self.max) meer")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(.regularMaterial, in: .capsule)
                    .overlay(Capsule().strokeBorder(.separator))
                    .transition(.opacity)
            }
        }
        .frame(width: 320, alignment: .trailing)
        .animation(.spring(duration: 0.35), value: toasts.map(\.id))
        .onHover { hovering = $0 }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Wijzigingen die wachten")
        // The keyboard focus on a toast stops the clock as the pointer does, so nothing leaves while being read.
        .task(id: hovering || focus != nil) {
            guard !hovering, focus == nil else { return }
            let step: Duration = .milliseconds(250)
            while !Task.isCancelled {
                try? await Task.sleep(for: step)
                guard !Task.isCancelled else { return }
                tick(step)
            }
        }
    }

    /// Counts every toast down, also the ones under "en N meer", and lets the ones whose time is up go.
    private func tick(_ step: Duration) {
        let ids = app.toasts.ids
        remaining = remaining.filter { ids.contains($0.key) }
        for id in ids {
            let left = (remaining[id] ?? Self.duration) - step
            if left <= .zero {
                remaining[id] = nil
                app.toasts.close(id)
            } else {
                remaining[id] = left
            }
        }
    }
}

/// One new proposal: what it does, its number, account and client, and a button to open it on Akkoord.
/// A button of a toast that can hold the keyboard focus.
enum ToastFocus: Hashable {
    case open(UInt64), close(UInt64)
}

private struct ToastView: View {
    let proposal: Proposal
    let focus: FocusState<ToastFocus?>.Binding
    let open: () -> Void
    let close: () -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: "checklist")
                .foregroundStyle(.tint)
                .font(.system(size: 15, weight: .medium))
                .padding(.top, 1)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                TitleText(title: proposal.title, lines: 2).fontWeight(.semibold)
                Text("Voorstel \(proposal.id) · \(proposal.account) · \(proposal.client)")
                    .font(.callout).foregroundStyle(.secondary).lineLimit(1)
                Button("Bekijken", action: open)
                    .focused(focus, equals: .open(proposal.id))
                    .controlSize(.small)
                    .padding(.top, 2)
            }
            Spacer(minLength: 0)
            Button("Melding sluiten", systemImage: "xmark", action: close)
                .focused(focus, equals: .close(proposal.id))
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .foregroundStyle(.secondary)
                .help("Sluiten")
        }
        .padding(12)
        .frame(width: 320, alignment: .leading)
        // A solid material, not clear glass: the text stays readable over a chart or a table.
        .background(.regularMaterial, in: .rect(cornerRadius: 14))
        .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(.separator))
        .shadow(color: .black.opacity(0.12), radius: 12, y: 4)
        .accessibilityElement(children: .contain)
    }
}
