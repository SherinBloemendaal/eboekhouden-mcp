import EbMcpKit
import SwiftUI

/// The title of a change in the room there is: the first of `Titles.shorter` that fits on `lines` lines at this width. The whole
/// title stands in the tooltip and is what VoiceOver says.
struct TitleText: View {
    let title: String
    var lines = 1

    var body: some View {
        ViewThatFits(in: .horizontal) {
            ForEach(Titles.shorter(title), id: \.self) { text in
                WithinLines(lines: lines) { Text(text) }
            }
            Text(Titles.last(title)).lineLimit(lines)
        }
        .help(title)
        .accessibilityLabel(title)
    }
}

/// Says as its ideal width the least width at which its text stays within `lines` lines, so ViewThatFits can choose by lines and
/// not only by the width of one line.
private struct WithinLines: Layout {
    let lines: Int

    /// The ideal size, measured once for a text: SwiftUI makes a new cache when the text or its font changes.
    func makeCache(subviews: Subviews) -> CGSize? { nil }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout CGSize?) -> CGSize {
        guard let text = subviews.first else { return .zero }
        guard proposal.width == nil else { return text.sizeThatFits(proposal) }
        let size = cache ?? ideal(text)
        cache = size
        return size
    }

    private func ideal(_ text: LayoutSubview) -> CGSize {
        let whole = text.sizeThatFits(.unspecified)
        guard lines > 1 else { return whole }
        func fits(_ width: CGFloat) -> Bool {
            text.sizeThatFits(.init(width: width, height: nil)).height <= whole.height * CGFloat(lines) + 0.5
        }
        var (narrow, wide) = (whole.width / CGFloat(lines) - 1, whole.width)
        while wide - narrow > 2 {
            let middle = (narrow + wide) / 2
            if fits(middle) { wide = middle } else { narrow = middle }
        }
        return CGSize(width: wide, height: text.sizeThatFits(.init(width: wide, height: nil)).height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout CGSize?) {
        subviews.first?.place(at: bounds.origin, proposal: .init(bounds.size))
    }
}
