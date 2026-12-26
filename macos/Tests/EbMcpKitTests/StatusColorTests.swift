import EbMcpKit
import Foundation
import Testing

/// A status can be read in every row it stands in: 4.5 to 1, as text of this size asks.
struct StatusColorTests {
    private typealias Rgb = [Double]

    private func rgb(_ hex: UInt32) -> Rgb { [16, 8, 0].map { Double((hex >> $0) & 0xFF) } }

    private func luminance(_ color: Rgb) -> Double {
        let linear = color.map { (value: Double) -> Double in
            let part = value / 255
            return part <= 0.03928 ? part / 12.92 : pow((part + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
    }

    /// The text on its wash (the system's colour at the strength `Chip` gives it) over the row.
    private func contrast(_ text: UInt32, wash: UInt32, strength: Double, row: UInt32) -> Double {
        let surface = zip(rgb(wash), rgb(row)).map { $0 * strength + $1 * (1 - strength) }
        let both = [luminance(rgb(text)), luminance(surface)].sorted()
        return (both[1] + 0.05) / (both[0] + 0.05)
    }

    @Test func everyStatusCanBeRead() {
        // Window, striped row, and a row that is chosen in a window without the focus.
        let rows: (light: [UInt32], dark: [UInt32]) = ([0xFFFFFF, 0xF4F4F5, 0xDCDCDC], [0x1E1E1E, 0x2A2A2A, 0x464646])
        for status in StatusColor.allCases {
            let wash: (light: UInt32, dark: UInt32, strength: Double) = switch status {
            case .plain: (0x000000, 0xFFFFFF, 0.08)
            case .info: (0x007AFF, 0x0A84FF, 0.12)
            case .warn: (0xFF9500, 0xFF9F0A, 0.14)
            case .ok: (0x34C759, 0x30D158, 0.14)
            case .bad: (0xFF3B30, 0xFF453A, 0.12)
            case .mcp: (0xCB30E0, 0xDB34F2, 0.13)
            }
            for row in rows.light {
                #expect(contrast(status.light, wash: wash.light, strength: wash.strength, row: row) >= 4.5, "\(status) light")
            }
            for row in rows.dark {
                #expect(contrast(status.dark, wash: wash.dark, strength: wash.strength, row: row) >= 4.5, "\(status) dark")
            }
        }
    }

    @Test func onlyWhatEbMcpPutsAboveAProposalWarns() {
        #expect(ApprovalTexts.isWarning("Let op, veranderd"))
        #expect(!ApprovalTexts.isWarning("Let op"))
        #expect(!ApprovalTexts.isWarning("Bericht, let op"))
    }
}
