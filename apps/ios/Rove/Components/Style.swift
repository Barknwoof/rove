import SwiftUI
import UIKit

extension Color {
    /// Follows the light or dark appearance by itself.
    init(_ colour: RoveColour) {
        self.init(uiColor: UIColor { traits in
            let rgb = traits.userInterfaceStyle == .dark ? colour.dark : colour.light
            func part(_ shift: UInt32) -> CGFloat { CGFloat((rgb >> shift) & 0xFF) / 255 }
            return UIColor(red: part(16), green: part(8), blue: part(0), alpha: 1)
        })
    }
}

extension View {
    /// Sets a text style of the design. It grows with the text size that the user chose.
    func roveText(_ style: RoveTypeStyle, _ colour: RoveColour = RoveColours.textPrimary) -> some View {
        modifier(RoveText(style: style, colour: colour))
    }
}

private struct RoveText: ViewModifier {
    let style: RoveTypeStyle
    let colour: RoveColour
    /// How much larger than the default the user wants text.
    @ScaledMetric private var scale: CGFloat = 1

    func body(content: Content) -> some View {
        content
            .font(.system(size: style.size * scale, weight: weight))
            .tracking(style.tracking * scale)
            .lineSpacing(max(0, style.lineHeight - style.size * Self.naturalLine) * scale)
            .foregroundStyle(Color(colour))
    }

    /// The line height of the system font as a share of its size.
    private static let naturalLine: CGFloat = 1.2

    private var weight: Font.Weight {
        switch style.weight {
        case ..<450: .regular
        case ..<550: .medium
        case ..<650: .semibold
        case ..<750: .bold
        default: .heavy
        }
    }
}
