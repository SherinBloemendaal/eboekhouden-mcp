/// The colours of a status as text, on its own soft wash: the system's green and orange are made for a surface, and as small
/// text on white they hardly show. Each holds 4.5 to 1 in light and in dark, also on a striped row and on one that is chosen
/// (StatusColorTests).
public enum StatusColor: CaseIterable, Sendable {
    case plain, info, warn, ok, bad
    /// A call of an AI client, purple as in the chart.
    case mcp

    /// Red, green and blue as 0xRRGGBB.
    public var light: UInt32 {
        switch self {
        case .plain: 0x4A4A50
        case .info: 0x0A4FA8
        case .warn: 0x7D4A00
        case .ok: 0x176327
        case .bad: 0xA81F15
        case .mcp: 0x7A1C8A
        }
    }

    public var dark: UInt32 {
        switch self {
        case .plain: 0xD1D1D6
        case .info: 0x8FC1FF
        case .warn: 0xFFC163
        case .ok: 0x5CE873
        case .bad: 0xFFACA7
        case .mcp: 0xF0A6FF
        }
    }
}
