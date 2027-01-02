// Generated from design/tokens.json by tools/tokens/tokens.py. Do not edit.
import CoreGraphics

/// One colour role as sRGB values for the light and the dark appearance.
struct RoveColour: Equatable, Sendable {
    let light: UInt32
    let dark: UInt32
}

enum RoveColours {
    static let surfaceBase = RoveColour(light: 0xFFFFFF, dark: 0x0E1011)
    static let surfaceSidebar = RoveColour(light: 0xF4F5F6, dark: 0x151819)
    static let surfaceRaised = RoveColour(light: 0xECEEEF, dark: 0x1D2022)
    static let surfaceHover = RoveColour(light: 0xE5E8E9, dark: 0x25292B)
    static let surfacePressed = RoveColour(light: 0xDADEE0, dark: 0x2F3437)
    static let textPrimary = RoveColour(light: 0x111416, dark: 0xF2F4F5)
    static let textSecondary = RoveColour(light: 0x4E565C, dark: 0xA9B1B6)
    static let textError = RoveColour(light: 0xA4161A, dark: 0xFF9A94)
    static let outlineSubtle = RoveColour(light: 0xDADEE0, dark: 0x2F3437)
    static let outlineStrong = RoveColour(light: 0x6A7278, dark: 0x868F95)
}

enum RoveAccent: String, CaseIterable, Sendable {
    case ember
    case amber
    case moss
    case tide
    case iris
    case rose
    case ink

    static let standard = RoveAccent.ember

    var accent: RoveColour {
        switch self {
        case .ember: RoveColour(light: 0xAD3502, dark: 0xF48B6A)
        case .amber: RoveColour(light: 0x825600, dark: 0xCF9F5A)
        case .moss: RoveColour(light: 0x2E6C28, dark: 0x82B47C)
        case .tide: RoveColour(light: 0x026783, dark: 0x63B1CF)
        case .iris: RoveColour(light: 0x5D4FB9, dark: 0xA29DF7)
        case .rose: RoveColour(light: 0xB22358, dark: 0xF783A0)
        case .ink: RoveColour(light: 0x222222, dark: 0xE8E8E8)
        }
    }

    var accentHover: RoveColour {
        switch self {
        case .ember: RoveColour(light: 0x962D01, dark: 0xFE9F81)
        case .amber: RoveColour(light: 0x704A02, dark: 0xDFAE69)
        case .moss: RoveColour(light: 0x1E5D19, dark: 0x91C48B)
        case .tide: RoveColour(light: 0x035870, dark: 0x73C1DF)
        case .iris: RoveColour(light: 0x5040A8, dark: 0xB2AFFE)
        case .rose: RoveColour(light: 0xA1084A, dark: 0xFE9AB2)
        case .ink: RoveColour(light: 0x161616, dark: 0xF8F8F8)
        }
    }

    var accentPressed: RoveColour {
        switch self {
        case .ember: RoveColour(light: 0x852600, dark: 0xDF7858)
        case .amber: RoveColour(light: 0x624001, dark: 0xBB8C47)
        case .moss: RoveColour(light: 0x10520A, dark: 0x70A16A)
        case .tide: RoveColour(light: 0x004C62, dark: 0x509EBB)
        case .iris: RoveColour(light: 0x46349B, dark: 0x8F8BE2)
        case .rose: RoveColour(light: 0x8F0040, dark: 0xE2708E)
        case .ink: RoveColour(light: 0x0D0D0D, dark: 0xD4D4D4)
        }
    }

    var onAccent: RoveColour {
        switch self {
        case .ember: RoveColour(light: 0xFFFFFF, dark: 0x0E1011)
        case .amber: RoveColour(light: 0xFFFFFF, dark: 0x0E1011)
        case .moss: RoveColour(light: 0xFFFFFF, dark: 0x0E1011)
        case .tide: RoveColour(light: 0xFFFFFF, dark: 0x0E1011)
        case .iris: RoveColour(light: 0xFFFFFF, dark: 0x0E1011)
        case .rose: RoveColour(light: 0xFFFFFF, dark: 0x0E1011)
        case .ink: RoveColour(light: 0xFFFFFF, dark: 0x0E1011)
        }
    }

    var accentSurface: RoveColour {
        switch self {
        case .ember: RoveColour(light: 0xFEE1D7, dark: 0x3F231B)
        case .amber: RoveColour(light: 0xF6E5CF, dark: 0x382810)
        case .moss: RoveColour(light: 0xDBEED9, dark: 0x1E311C)
        case .tide: RoveColour(light: 0xD0EDFA, dark: 0x0D303C)
        case .iris: RoveColour(light: 0xE5E5FE, dark: 0x292841)
        case .rose: RoveColour(light: 0xFEDFE5, dark: 0x3E2128)
        case .ink: RoveColour(light: 0xE8E8E8, dark: 0x2B2B2B)
        }
    }
}

/// Sizes at the default text size. Scale them with Dynamic Type, for example with `@ScaledMetric`.
struct RoveTypeStyle: Equatable, Sendable {
    let size: CGFloat
    let lineHeight: CGFloat
    /// 100 to 900, as in CSS.
    let weight: Int
    let tracking: CGFloat
}

enum RoveType {
    static let display = RoveTypeStyle(size: 40, lineHeight: 44, weight: 800, tracking: -1.0)
    static let title = RoveTypeStyle(size: 24, lineHeight: 30, weight: 700, tracking: -0.36)
    static let heading = RoveTypeStyle(size: 18, lineHeight: 24, weight: 600, tracking: 0)
    static let body = RoveTypeStyle(size: 16, lineHeight: 24, weight: 400, tracking: 0)
    static let label = RoveTypeStyle(size: 15, lineHeight: 20, weight: 500, tracking: 0)
    static let labelStrong = RoveTypeStyle(size: 15, lineHeight: 20, weight: 700, tracking: 0)
    static let caption = RoveTypeStyle(size: 13, lineHeight: 18, weight: 500, tracking: 0.13)
}

enum RoveSpacing {
    static let hairline: CGFloat = 1
    static let xxs: CGFloat = 2
    static let xs: CGFloat = 4
    static let sm: CGFloat = 8
    static let md: CGFloat = 12
    static let lg: CGFloat = 16
    static let xl: CGFloat = 24
    static let xxl: CGFloat = 32
    static let xxxl: CGFloat = 48
    static let page: CGFloat = 40
}

enum RoveRadius {
    static let control: CGFloat = 6
    static let artwork: CGFloat = 4
    static let panel: CGFloat = 10
    static let full: CGFloat = 999
}

enum RoveIcon {
    static let sm: CGFloat = 16
    static let md: CGFloat = 20
    static let lg: CGFloat = 24
    static let hero: CGFloat = 56
}

enum RoveSize {
    static let control: CGFloat = 36
    static let touchTarget: CGFloat = 48
    static let navItem: CGFloat = 32
    static let sidebar: CGFloat = 232
    static let rail: CGFloat = 64
    static let playerArtwork: CGFloat = 56
    static let playButton: CGFloat = 44
    static let tile: CGFloat = 168
    static let reading: CGFloat = 520
    static let artworkHero: CGFloat = 200
    static let focusRing: CGFloat = 2
}

/// Durations in seconds.
enum RoveMotion {
    static let quick = 0.12
    static let gentle = 0.2
}
