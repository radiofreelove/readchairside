//! Module 1 (`DesignTokens`): All 4 locked WCAG 2.2 warm palettes (`CompanionPalette`),
//! typography scale multipliers (`1.0`, `1.2`, `1.4`), `3.1x` Dynamic Type scaling math,
//! touch-target/spacing constants, and WCAG relative-luminance contrast math.

use chairside_types::{PaletteTokens, RgbColor};
use serde::{Deserialize, Serialize};

/// Allowed in-app comfort text scale multipliers.
pub const ALLOWED_TEXT_SCALES: [f64; 3] = [1.0, 1.2, 1.4];

/// Minimum effective Dynamic Type multiplier (`ComfortTextScaler.minFactor`).
pub const MIN_EFFECTIVE_TEXT_SCALE: f64 = 0.85;

/// Maximum effective Dynamic Type multiplier (`ComfortTextScaler.maxFactor`, `AX5` + `1.4x` cap).
pub const MAX_EFFECTIVE_TEXT_SCALE: f64 = 3.1;

/// Minimum interactive action pill height in points (`QuietNodButton`, `SaveForOncologistButton`, sheet links).
pub const MIN_PILL_HEIGHT_PT: f64 = 52.0;

/// Minimum interactive action pill width in points.
pub const MIN_PILL_WIDTH_PT: f64 = 56.0;

/// Minimum `BottomThumbBar` touch target height and width in points (`56x56pt`).
pub const MIN_BOTTOM_THUMB_HEIGHT_PT: f64 = 56.0;

/// Default resting height of `BottomThumbBar` in portrait orientation.
pub const BOTTOM_THUMB_BAR_HEIGHT_PT: f64 = 72.0;

/// Extra clearance above the iOS Home Indicator so one-handed taps never trigger home-swipe.
pub const EXTRA_BOTTOM_SAFE_BUFFER_PT: f64 = 8.0;

/// Maximum readable measure for feed cards on iPadOS and wide viewports.
pub const MAX_FEED_CONTENT_WIDTH_PT: f64 = 680.0;

/// Top calm masthead fraction (`QuietPresenceHeader`) guaranteed to hold zero interactive controls.
pub const HEADER_SAFE_TOP_FRACTION: f64 = 0.25;

/// Effective Dynamic Type threshold (`> 1.5x`) above which horizontal pill rows and segmented controls stack vertically.
pub const VERTICAL_PILL_STACK_SCALE_THRESHOLD: f64 = 1.5;

/// Effective Dynamic Type threshold (`>= 1.35x`) at which `BottomThumbBar` switches to multi-line wrap mode.
pub const THUMB_BAR_WRAP_SCALE_THRESHOLD: f64 = 1.35;

/// Keyboard / Switch Control amber focus ring border width in points.
pub const FOCUS_RING_WIDTH_PT: f64 = 2.5;

/// Maximum normalized blue-channel allowance above `max(r, g)` (`b <= max(r, g) + 0.08`).
pub const WARM_BLUE_CEILING_DELTA: f64 = 0.08;

/// Offline bundled editorial serif headline font family (`assets/fonts/SourceSerif4.ttf`).
pub const SERIF_FONT_FAMILY: &str = "SourceSerif4";

/// Offline bundled hyperlegible sans body and UI font family (`assets/fonts/AtkinsonHyperlegibleNext.ttf`).
pub const BODY_FONT_FAMILY: &str = "AtkinsonHyperlegibleNext";

/// Offline bundled monospace metadata/date/index font family (`assets/fonts/AtkinsonHyperlegibleMono.ttf`).
pub const MONO_FONT_FAMILY: &str = "AtkinsonHyperlegibleMono";

/// Enumerates the 4 locked Chairside warm palettes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Enum)]
pub enum PaletteVariant {
    /// Warm Dark (default) (`canvas #1A1715`).
    WarmDark,
    /// Warm Paper daylight alternative (`canvas #EFE8DC`).
    WarmPaper,
    /// Warm Dark High Contrast (`canvas #1A1715`, AAA `>= 7.0:1` across all surfaces).
    WarmDarkHighContrast,
    /// Warm Paper High Contrast (`canvas #EFE8DC`, AAA `>= 7.0:1` across all surfaces).
    WarmPaperHighContrast,
}

/// Typed opaque sRGB / RGBA color record exported across `UniFFI` for direct SwiftUI `Color(.sRGB, ...)` binding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct SrgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
    pub red_norm: f64,
    pub green_norm: f64,
    pub blue_norm: f64,
    pub alpha_norm: f64,
    pub hex: String,
}

impl SrgbColor {
    /// Converts a canonical [`RgbColor`] into a full opaque [`SrgbColor`] record.
    #[must_use]
    pub fn from_rgb(rgb: RgbColor) -> Self {
        Self {
            r: rgb.r,
            g: rgb.g,
            b: rgb.b,
            a: 255,
            red_norm: f64::from(rgb.r) / 255.0,
            green_norm: f64::from(rgb.g) / 255.0,
            blue_norm: f64::from(rgb.b) / 255.0,
            alpha_norm: 1.0,
            hex: rgb.to_hex(),
        }
    }

    /// Constructs an opaque [`SrgbColor`] from 8-bit sRGB channels.
    #[must_use]
    pub fn opaque(r: u8, g: u8, b: u8) -> Self {
        Self::from_rgb(RgbColor::new(r, g, b))
    }
}

/// Complete 10-token `CompanionTokens` color palette exported across `UniFFI`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct CompanionPalette {
    pub variant: PaletteVariant,
    pub name: String,
    pub is_paper: bool,
    pub is_high_contrast: bool,
    pub canvas: SrgbColor,
    pub card: SrgbColor,
    pub well: SrgbColor,
    pub border: SrgbColor,
    pub control_border: SrgbColor,
    pub primary_text: SrgbColor,
    pub secondary_text: SrgbColor,
    pub sage: SrgbColor,
    pub amber: SrgbColor,
    pub presence: SrgbColor,
}

impl CompanionPalette {
    #[must_use]
    fn from_tokens(variant: PaletteVariant, tokens: PaletteTokens) -> Self {
        Self {
            variant,
            name: String::from(tokens.name),
            is_paper: tokens.is_paper,
            is_high_contrast: tokens.is_high_contrast,
            canvas: SrgbColor::from_rgb(tokens.canvas),
            card: SrgbColor::from_rgb(tokens.card),
            well: SrgbColor::from_rgb(tokens.well),
            border: SrgbColor::from_rgb(tokens.border),
            control_border: SrgbColor::from_rgb(tokens.control_border),
            primary_text: SrgbColor::from_rgb(tokens.primary_text),
            secondary_text: SrgbColor::from_rgb(tokens.secondary_text),
            sage: SrgbColor::from_rgb(tokens.sage),
            amber: SrgbColor::from_rgb(tokens.amber),
            presence: SrgbColor::from_rgb(tokens.presence),
        }
    }

    /// Returns all 10 surface, border, text, and accent tokens in deterministic order.
    #[must_use]
    pub fn all_colors(&self) -> [&SrgbColor; 10] {
        [
            &self.canvas,
            &self.card,
            &self.well,
            &self.border,
            &self.control_border,
            &self.primary_text,
            &self.secondary_text,
            &self.sage,
            &self.amber,
            &self.presence,
        ]
    }
}

/// Typography, touch-target, and responsive layout constants exported across `UniFFI`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct DesignLayoutTokens {
    pub allowed_text_scales: Vec<f64>,
    pub min_effective_text_scale: f64,
    pub max_effective_text_scale: f64,
    pub min_pill_height_pt: f64,
    pub min_pill_width_pt: f64,
    pub min_bottom_thumb_height_pt: f64,
    pub min_bottom_thumb_width_pt: f64,
    pub bottom_thumb_bar_height_pt: f64,
    pub extra_bottom_safe_buffer_pt: f64,
    pub max_feed_content_width_pt: f64,
    pub header_safe_top_fraction: f64,
    pub vertical_pill_stack_scale_threshold: f64,
    pub thumb_bar_wrap_scale_threshold: f64,
    pub focus_ring_width_pt: f64,
    pub warm_blue_ceiling_delta: f64,
    pub serif_font_family: String,
    pub body_font_family: String,
    pub mono_font_family: String,
    pub headline_size_pt: f64,
    pub masthead_size_pt: f64,
    pub body_layer_one_size_pt: f64,
    pub body_layer_two_size_pt: f64,
    pub secondary_size_pt: f64,
    pub ui_label_size_pt: f64,
    pub badge_size_pt: f64,
    pub nod_label_size_pt: f64,
}

/// Normalizes an arbitrary text scale multiplier to one of `[1.0, 1.2, 1.4]` (falling back to `1.0`).
#[uniffi::export]
#[must_use]
pub fn normalize_text_scale(raw_scale: f64) -> f64 {
    if !raw_scale.is_finite() {
        return 1.0;
    }
    for allowed in ALLOWED_TEXT_SCALES {
        if (raw_scale - allowed).abs() < 0.001 {
            return allowed;
        }
    }
    1.0
}

/// Composes an OS Dynamic Type multiplier with the reader's comfort text scale (`1.0`, `1.2`, `1.4`),
/// clamping the resulting effective scale to `[0.85, 3.1]` (`ComfortTextScaler`).
#[uniffi::export]
#[must_use]
pub fn clamp_effective_text_scale(system_scale: f64, comfort_multiplier: f64) -> f64 {
    let safe_system = if system_scale.is_finite() && system_scale > 0.0 {
        system_scale
    } else {
        1.0
    };
    let multiplier = normalize_text_scale(comfort_multiplier);
    (safe_system * multiplier).clamp(MIN_EFFECTIVE_TEXT_SCALE, MAX_EFFECTIVE_TEXT_SCALE)
}

/// Scales a base font size in points using the OS Dynamic Type scaled size and comfort multiplier,
/// clamping strictly to `[base_font_pt * 0.85, base_font_pt * 3.1]` (`ComfortTextScaler.scale`).
#[uniffi::export]
#[must_use]
pub fn scale_font_size_pt(
    base_font_pt: f64,
    system_scaled_font_pt: f64,
    comfort_multiplier: f64,
) -> f64 {
    if !base_font_pt.is_finite() || base_font_pt <= 0.0 {
        return 0.0;
    }
    let safe_scaled = if system_scaled_font_pt.is_finite() && system_scaled_font_pt > 0.0 {
        system_scaled_font_pt
    } else {
        base_font_pt
    };
    let multiplier = normalize_text_scale(comfort_multiplier);
    (safe_scaled * multiplier).clamp(
        base_font_pt * MIN_EFFECTIVE_TEXT_SCALE,
        base_font_pt * MAX_EFFECTIVE_TEXT_SCALE,
    )
}

/// Returns the [`CompanionPalette`] for a specific [`PaletteVariant`].
#[uniffi::export]
#[must_use]
pub fn companion_palette_for_variant(variant: PaletteVariant) -> CompanionPalette {
    let tokens = match variant {
        PaletteVariant::WarmDark => PaletteTokens::WARM_DARK,
        PaletteVariant::WarmPaper => PaletteTokens::WARM_PAPER,
        PaletteVariant::WarmDarkHighContrast => PaletteTokens::WARM_DARK_HIGH_CONTRAST,
        PaletteVariant::WarmPaperHighContrast => PaletteTokens::WARM_PAPER_HIGH_CONTRAST,
    };
    CompanionPalette::from_tokens(variant, tokens)
}

/// Resolves the active [`CompanionPalette`] for `(paper_mode, high_contrast)`.
#[uniffi::export]
#[must_use]
pub fn resolve_companion_palette(paper_mode: bool, high_contrast: bool) -> CompanionPalette {
    let variant = match (paper_mode, high_contrast) {
        (false, false) => PaletteVariant::WarmDark,
        (true, false) => PaletteVariant::WarmPaper,
        (false, true) => PaletteVariant::WarmDarkHighContrast,
        (true, true) => PaletteVariant::WarmPaperHighContrast,
    };
    companion_palette_for_variant(variant)
}

/// Returns all 4 locked Chairside palettes (`WarmDark`, `WarmPaper`, `WarmDarkHighContrast`, `WarmPaperHighContrast`).
#[uniffi::export]
#[must_use]
pub fn all_companion_palettes() -> Vec<CompanionPalette> {
    vec![
        companion_palette_for_variant(PaletteVariant::WarmDark),
        companion_palette_for_variant(PaletteVariant::WarmPaper),
        companion_palette_for_variant(PaletteVariant::WarmDarkHighContrast),
        companion_palette_for_variant(PaletteVariant::WarmPaperHighContrast),
    ]
}

/// Returns the locked typography, spacing, and touch-target layout constants.
#[uniffi::export]
#[must_use]
pub fn design_layout_tokens() -> DesignLayoutTokens {
    DesignLayoutTokens {
        allowed_text_scales: ALLOWED_TEXT_SCALES.to_vec(),
        min_effective_text_scale: MIN_EFFECTIVE_TEXT_SCALE,
        max_effective_text_scale: MAX_EFFECTIVE_TEXT_SCALE,
        min_pill_height_pt: MIN_PILL_HEIGHT_PT,
        min_pill_width_pt: MIN_PILL_WIDTH_PT,
        min_bottom_thumb_height_pt: MIN_BOTTOM_THUMB_HEIGHT_PT,
        min_bottom_thumb_width_pt: MIN_BOTTOM_THUMB_HEIGHT_PT,
        bottom_thumb_bar_height_pt: BOTTOM_THUMB_BAR_HEIGHT_PT,
        extra_bottom_safe_buffer_pt: EXTRA_BOTTOM_SAFE_BUFFER_PT,
        max_feed_content_width_pt: MAX_FEED_CONTENT_WIDTH_PT,
        header_safe_top_fraction: HEADER_SAFE_TOP_FRACTION,
        vertical_pill_stack_scale_threshold: VERTICAL_PILL_STACK_SCALE_THRESHOLD,
        thumb_bar_wrap_scale_threshold: THUMB_BAR_WRAP_SCALE_THRESHOLD,
        focus_ring_width_pt: FOCUS_RING_WIDTH_PT,
        warm_blue_ceiling_delta: WARM_BLUE_CEILING_DELTA,
        serif_font_family: String::from(SERIF_FONT_FAMILY),
        body_font_family: String::from(BODY_FONT_FAMILY),
        mono_font_family: String::from(MONO_FONT_FAMILY),
        headline_size_pt: 21.0,
        masthead_size_pt: 24.0,
        body_layer_one_size_pt: 18.0,
        body_layer_two_size_pt: 17.0,
        secondary_size_pt: 17.0,
        ui_label_size_pt: 15.0,
        badge_size_pt: 13.5,
        nod_label_size_pt: 15.0,
    }
}

fn srgb_channel_to_linear(channel_u8: u8) -> f64 {
    let v = f64::from(channel_u8) / 255.0;
    if v <= 0.03928 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Computes WCAG 2.x relative luminance `L` in `[0.0, 1.0]`.
#[uniffi::export]
#[must_use]
pub fn wcag_relative_luminance(color: &SrgbColor) -> f64 {
    let r = srgb_channel_to_linear(color.r);
    let g = srgb_channel_to_linear(color.g);
    let b = srgb_channel_to_linear(color.b);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Computes WCAG 2.x contrast ratio `(L_hi + 0.05) / (L_lo + 0.05)` in `[1.0, 21.0]`.
#[uniffi::export]
#[must_use]
pub fn wcag_contrast_ratio(foreground: &SrgbColor, background: &SrgbColor) -> f64 {
    let l1 = wcag_relative_luminance(foreground);
    let l2 = wcag_relative_luminance(background);
    let hi = l1.max(l2);
    let lo = l1.min(l2);
    (hi + 0.05) / (lo + 0.05)
}

/// Verifies that a color is never pure `#FFFFFF` and satisfies the warm blue-channel ceiling
/// `b <= max(r, g) + 0.08`.
#[uniffi::export]
#[must_use]
pub fn color_satisfies_warmth_ceiling(color: &SrgbColor) -> bool {
    if color.r == 0xFF && color.g == 0xFF && color.b == 0xFF {
        return false;
    }
    let rf = f64::from(color.r) / 255.0;
    let gf = f64::from(color.g) / 255.0;
    let bf = f64::from(color.b) / 255.0;
    bf <= rf.max(gf) + WARM_BLUE_CEILING_DELTA
}
