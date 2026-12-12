import ChairsideCoreKit
import CoreText
import SwiftUI
import UIKit

// MARK: - Palette

/// SwiftUI projection of the four locked warm `CompanionPalette`s from `chairside-core`
/// (zero `#FFFFFF`, zero hospital blue). The Rust core is the single source of colour truth.
struct ChairsidePalette: Sendable, Equatable {
    let isPaper: Bool
    let isHighContrast: Bool
    let canvas: Color
    let card: Color
    let well: Color
    let border: Color
    let controlBorder: Color
    let primaryText: Color
    let secondaryText: Color
    let sage: Color
    let amber: Color
    let presence: Color

    init(_ palette: CompanionPalette) {
        isPaper = palette.isPaper
        isHighContrast = palette.isHighContrast
        canvas = Color(srgb: palette.canvas)
        card = Color(srgb: palette.card)
        well = Color(srgb: palette.well)
        border = Color(srgb: palette.border)
        controlBorder = Color(srgb: palette.controlBorder)
        primaryText = Color(srgb: palette.primaryText)
        secondaryText = Color(srgb: palette.secondaryText)
        sage = Color(srgb: palette.sage)
        amber = Color(srgb: palette.amber)
        presence = Color(srgb: palette.presence)
    }

    static func resolve(paperMode: Bool, highContrast: Bool) -> ChairsidePalette {
        ChairsidePalette(resolveCompanionPalette(paperMode: paperMode, highContrast: highContrast))
    }

    static let warmDark = ChairsidePalette.resolve(paperMode: false, highContrast: false)
}

extension Color {
    init(srgb color: SrgbColor) {
        self.init(
            .sRGB,
            red: color.redNorm,
            green: color.greenNorm,
            blue: color.blueNorm,
            opacity: color.alphaNorm
        )
    }
}

// MARK: - Scale context

/// Composes the OS Dynamic Type size with the reader's in-app comfort multiplier
/// (`1.0x` / `1.2x` / `1.4x`) and clamps the result to the locked `[0.85, 3.1]` window
/// (`clampEffectiveTextScale` / `ComfortTextScaler` parity).
struct ChairsideScale: Sendable, Equatable {
    var dynamicTypeSize: DynamicTypeSize
    var comfortMultiplier: Double

    static let standard = ChairsideScale(dynamicTypeSize: .large, comfortMultiplier: 1.0)

    /// Ratio of the OS-scaled body size to the 17pt `.large` baseline (AX5 is roughly `3.1x`).
    @MainActor var systemFactor: Double {
        let category = UIContentSizeCategory(dynamicTypeSize)
        let traits = UITraitCollection(preferredContentSizeCategory: category)
        let scaled = UIFontMetrics(forTextStyle: .body).scaledValue(for: 17, compatibleWith: traits)
        return Double(scaled) / 17.0
    }

    /// Effective text scale used for layout decisions (vertical pill stacks, thumb bar wrapping).
    @MainActor var effective: Double {
        clampEffectiveTextScale(systemScale: systemFactor, comfortMultiplier: comfortMultiplier)
    }

    /// Above `1.5x` every horizontal pill row and segmented control stacks vertically.
    @MainActor var prefersVerticalStacks: Bool {
        effective > designLayoutTokens().verticalPillStackScaleThreshold
    }

    /// Scales a base point size along Apple's per-style Dynamic Type curve, multiplies by the
    /// comfort multiplier, and clamps to `[0.85x, 3.1x]` of the base via `scaleFontSizePt`.
    @MainActor func pointSize(base: Double, textStyle: ChairsideTextStyle) -> CGFloat {
        let category = UIContentSizeCategory(dynamicTypeSize)
        let traits = UITraitCollection(preferredContentSizeCategory: category)
        let systemScaled = UIFontMetrics(forTextStyle: textStyle.uiTextStyle)
            .scaledValue(for: CGFloat(base), compatibleWith: traits)
        return CGFloat(
            scaleFontSizePt(
                baseFontPt: base,
                systemScaledFontPt: Double(systemScaled),
                comfortMultiplier: comfortMultiplier
            )
        )
    }
}

// MARK: - Environment

private struct ChairsidePaletteKey: EnvironmentKey {
    static let defaultValue: ChairsidePalette = .warmDark
}

private struct ChairsideScaleKey: EnvironmentKey {
    static let defaultValue: ChairsideScale = .standard
}

extension EnvironmentValues {
    var chairsidePalette: ChairsidePalette {
        get { self[ChairsidePaletteKey.self] }
        set { self[ChairsidePaletteKey.self] = newValue }
    }

    var chairsideScale: ChairsideScale {
        get { self[ChairsideScaleKey.self] }
        set { self[ChairsideScaleKey.self] = newValue }
    }
}

// MARK: - Typography

/// Offline bundled typography: Source Serif 4 (editorial headlines), Atkinson Hyperlegible Next
/// (body prose and UI), and Atkinson Hyperlegible Mono (dates, evidence badges, metrics).
///
/// The three bundled files are variable fonts. They are loaded by their default-instance
/// PostScript names and the `wght` axis is set explicitly, so weights never depend on how
/// CoreText names the named instances. If a face ever fails to load, the matching system
/// design (serif / default / monospaced) is used instead; nothing is fetched from the network.
enum ChairsideFontFamily: Sendable {
    case serif
    case body
    case mono

    var postScriptName: String {
        switch self {
        case .serif: "SourceSerif4Roman-Regular"
        case .body: "AtkinsonHyperlegibleNext-Regular"
        case .mono: "AtkinsonHyperlegibleMono-ExtraLight"
        }
    }

    var systemDesign: UIFontDescriptor.SystemDesign {
        switch self {
        case .serif: .serif
        case .body: .default
        case .mono: .monospaced
        }
    }
}

/// Sendable mirror of `UIFont.TextStyle` used to pick Apple's per-style Dynamic Type curve.
enum ChairsideTextStyle: Sendable, Equatable {
    case title2
    case title3
    case body
    case subheadline
    case footnote

    var uiTextStyle: UIFont.TextStyle {
        switch self {
        case .title2: .title2
        case .title3: .title3
        case .body: .body
        case .subheadline: .subheadline
        case .footnote: .footnote
        }
    }
}

struct ChairsideTextRole: Sendable, Equatable {
    let family: ChairsideFontFamily
    let baseSize: Double
    let weight: Double
    let textStyle: ChairsideTextStyle
    let lineSpacingFactor: Double

    func sized(_ size: Double) -> ChairsideTextRole {
        ChairsideTextRole(
            family: family,
            baseSize: size,
            weight: weight,
            textStyle: textStyle,
            lineSpacingFactor: lineSpacingFactor
        )
    }

    func weighted(_ value: Double) -> ChairsideTextRole {
        ChairsideTextRole(
            family: family,
            baseSize: baseSize,
            weight: value,
            textStyle: textStyle,
            lineSpacingFactor: lineSpacingFactor
        )
    }

    // Base sizes mirror `design_layout_tokens()` (headline 21, masthead 24, layer one 18,
    // layer two 17, secondary 17, UI label 15, badge 13.5, nod label 15).
    static let masthead = ChairsideTextRole(family: .serif, baseSize: 24, weight: 600, textStyle: .title2, lineSpacingFactor: 0.25)
    static let headline = ChairsideTextRole(family: .serif, baseSize: 21, weight: 600, textStyle: .title3, lineSpacingFactor: 0.30)
    static let bodyLayerOne = ChairsideTextRole(family: .body, baseSize: 18, weight: 400, textStyle: .body, lineSpacingFactor: 0.50)
    static let bodyLayerTwo = ChairsideTextRole(family: .body, baseSize: 17, weight: 400, textStyle: .body, lineSpacingFactor: 0.55)
    static let secondary = ChairsideTextRole(family: .body, baseSize: 17, weight: 400, textStyle: .body, lineSpacingFactor: 0.50)
    static let uiLabel = ChairsideTextRole(family: .body, baseSize: 15, weight: 600, textStyle: .subheadline, lineSpacingFactor: 0.35)
    static let badge = ChairsideTextRole(family: .mono, baseSize: 13.5, weight: 500, textStyle: .footnote, lineSpacingFactor: 0.30)
    static let nodLabel = ChairsideTextRole(family: .body, baseSize: 15, weight: 600, textStyle: .subheadline, lineSpacingFactor: 0.35)
}

@MainActor
enum ChairsideFontCache {
    private struct Key: Hashable {
        let postScriptName: String
        let size: CGFloat
        let weight: Double
    }

    private static var cache: [Key: Font] = [:]
    private static let weightAxisTag = 0x7767_6874 // 'wght'

    static func font(for role: ChairsideTextRole, pointSize: CGFloat) -> Font {
        let rounded = (pointSize * 2).rounded() / 2
        let key = Key(postScriptName: role.family.postScriptName, size: rounded, weight: role.weight)
        if let cached = cache[key] {
            return cached
        }
        let resolved = makeFont(role: role, pointSize: rounded)
        cache[key] = resolved
        return resolved
    }

    private static func makeFont(role: ChairsideTextRole, pointSize: CGFloat) -> Font {
        if let base = UIFont(name: role.family.postScriptName, size: pointSize) {
            let variationKey = UIFontDescriptor.AttributeName(rawValue: kCTFontVariationAttribute as String)
            let descriptor = base.fontDescriptor.addingAttributes([
                variationKey: [weightAxisTag: role.weight],
            ])
            let varied = UIFont(descriptor: descriptor, size: pointSize)
            return Font(varied as CTFont)
        }
        let systemWeight: UIFont.Weight = switch role.weight {
        case ..<450: .regular
        case ..<550: .medium
        case ..<650: .semibold
        default: .bold
        }
        let system = UIFont.systemFont(ofSize: pointSize, weight: systemWeight)
        let designed = system.fontDescriptor.withDesign(role.family.systemDesign) ?? system.fontDescriptor
        return Font(UIFont(descriptor: designed, size: pointSize) as CTFont)
    }
}

private struct ChairsideFontModifier: ViewModifier {
    @Environment(\.chairsideScale) private var scale
    let role: ChairsideTextRole

    func body(content: Content) -> some View {
        let size = scale.pointSize(base: role.baseSize, textStyle: role.textStyle)
        content
            .font(ChairsideFontCache.font(for: role, pointSize: size))
            .lineSpacing(size * role.lineSpacingFactor * 0.5)
    }
}

extension View {
    /// Applies a bundled Chairside face sized by OS Dynamic Type x comfort multiplier (capped at `3.1x`).
    func chairsideFont(_ role: ChairsideTextRole) -> some View {
        modifier(ChairsideFontModifier(role: role))
    }

    /// Wrapping text that never truncates: unlimited lines, vertical growth allowed.
    func neverTruncate() -> some View {
        lineLimit(nil).fixedSize(horizontal: false, vertical: true)
    }
}

// MARK: - Shared control styles

enum PillAccent: Sendable {
    case amber
    case sage

    func color(in palette: ChairsidePalette) -> Color {
        switch self {
        case .amber: palette.amber
        case .sage: palette.sage
        }
    }
}

/// Rounded outlined pill used by every action button (`>= 52pt` tall, `>= 56pt` wide).
struct PillButtonStyle: ButtonStyle {
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    var isOn: Bool = false
    var accent: PillAccent = .amber
    var cornerRadius: CGFloat = 26
    var fillWidth: Bool = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .frame(minWidth: 56, maxWidth: fillWidth ? .infinity : nil, minHeight: 52)
            .background(
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .fill(isOn ? palette.well : palette.card)
            )
            .overlay(
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .strokeBorder(isOn ? accent.color(in: palette) : palette.controlBorder, lineWidth: 1.5)
            )
            .contentShape(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
            .opacity(configuration.isPressed ? 0.78 : 1)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

/// Quiet text-only button with a 52pt minimum target (used for secondary links and toggles).
struct QuietTextButtonStyle: ButtonStyle {
    var minHeight: CGFloat = 52

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .padding(.horizontal, 10)
            .padding(.vertical, 10)
            .frame(minWidth: 56, minHeight: minHeight)
            .contentShape(Rectangle())
            .opacity(configuration.isPressed ? 0.7 : 1)
    }
}
