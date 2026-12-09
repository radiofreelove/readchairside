//! Locked WCAG 2.2 warm palettes (zero `#FFFFFF`, zero hospital blue) and clinical glossary
//! types matching `assets/clinical/clinical_terms.json`.

use serde::{Deserialize, Serialize};

/// 24-bit opaque sRGB color token with zero pure white (`#FFFFFF`) and zero hospital blue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    /// Constructs an sRGB color from 8-bit channels.
    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Formats the color as an uppercase `#RRGGBB` hex literal.
    #[must_use]
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Returns `true` when the color is pure white (`#FFFFFF`), which is forbidden in Chairside.
    #[must_use]
    pub const fn is_pure_white(self) -> bool {
        self.r == 0xFF && self.g == 0xFF && self.b == 0xFF
    }

    /// Returns `true` when the normalized blue channel satisfies `b <= max(r, g) + 0.08`
    /// (the Chairside zero-hospital-blue invariant).
    #[must_use]
    pub fn satisfies_warmth_invariant(self) -> bool {
        let rf = f64::from(self.r) / 255.0;
        let gf = f64::from(self.g) / 255.0;
        let bf = f64::from(self.b) / 255.0;
        bf <= rf.max(gf) + 0.08
    }
}

/// Complete surface, text, border, and accent token set for one Chairside reader palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaletteTokens {
    pub name: &'static str,
    pub is_paper: bool,
    pub is_high_contrast: bool,
    pub canvas: RgbColor,
    pub card: RgbColor,
    pub well: RgbColor,
    pub border: RgbColor,
    pub control_border: RgbColor,
    pub primary_text: RgbColor,
    pub secondary_text: RgbColor,
    pub sage: RgbColor,
    pub amber: RgbColor,
    pub presence: RgbColor,
}

impl PaletteTokens {
    /// Warm Dark (default) reader palette.
    pub const WARM_DARK: Self = Self {
        name: "Warm Dark",
        is_paper: false,
        is_high_contrast: false,
        canvas: RgbColor::new(0x1A, 0x17, 0x15),
        card: RgbColor::new(0x24, 0x20, 0x1D),
        well: RgbColor::new(0x2E, 0x29, 0x25),
        border: RgbColor::new(0x3A, 0x33, 0x2E),
        control_border: RgbColor::new(0x85, 0x7B, 0x71),
        primary_text: RgbColor::new(0xED, 0xE6, 0xDC),
        secondary_text: RgbColor::new(0xB8, 0xAF, 0xA3),
        sage: RgbColor::new(0x8F, 0xB9, 0x96),
        amber: RgbColor::new(0xDF, 0xA8, 0x6A),
        presence: RgbColor::new(0xA3, 0xBF, 0xA8),
    };

    /// Warm Paper daylight reader palette.
    pub const WARM_PAPER: Self = Self {
        name: "Warm Paper",
        is_paper: true,
        is_high_contrast: false,
        canvas: RgbColor::new(0xEF, 0xE8, 0xDC),
        card: RgbColor::new(0xF8, 0xF3, 0xEB),
        well: RgbColor::new(0xE6, 0xDE, 0xC9),
        border: RgbColor::new(0xD5, 0xCB, 0xB8),
        control_border: RgbColor::new(0x78, 0x6E, 0x62),
        primary_text: RgbColor::new(0x23, 0x1F, 0x1C),
        secondary_text: RgbColor::new(0x57, 0x4E, 0x46),
        sage: RgbColor::new(0x2D, 0x5A, 0x3C),
        amber: RgbColor::new(0x8A, 0x4F, 0x17),
        presence: RgbColor::new(0x3E, 0x6B, 0x4E),
    };

    /// Warm Dark High Contrast reader palette.
    pub const WARM_DARK_HIGH_CONTRAST: Self = Self {
        name: "Warm Dark High Contrast",
        is_paper: false,
        is_high_contrast: true,
        canvas: RgbColor::new(0x1A, 0x17, 0x15),
        card: RgbColor::new(0x24, 0x20, 0x1D),
        well: RgbColor::new(0x2E, 0x29, 0x25),
        border: RgbColor::new(0x7D, 0x73, 0x69),
        control_border: RgbColor::new(0xA6, 0x9C, 0x91),
        primary_text: RgbColor::new(0xF7, 0xF2, 0xEA),
        secondary_text: RgbColor::new(0xD4, 0xCB, 0xC0),
        sage: RgbColor::new(0xA6, 0xD4, 0xAD),
        amber: RgbColor::new(0xF0, 0xBD, 0x7E),
        presence: RgbColor::new(0xB5, 0xD4, 0xBA),
    };

    /// Warm Paper High Contrast reader palette.
    pub const WARM_PAPER_HIGH_CONTRAST: Self = Self {
        name: "Warm Paper High Contrast",
        is_paper: true,
        is_high_contrast: true,
        canvas: RgbColor::new(0xEF, 0xE8, 0xDC),
        card: RgbColor::new(0xF8, 0xF3, 0xEB),
        well: RgbColor::new(0xE6, 0xDE, 0xC9),
        border: RgbColor::new(0x82, 0x77, 0x6B),
        control_border: RgbColor::new(0x59, 0x50, 0x46),
        primary_text: RgbColor::new(0x17, 0x14, 0x12),
        secondary_text: RgbColor::new(0x40, 0x39, 0x32),
        sage: RgbColor::new(0x1C, 0x47, 0x2A),
        amber: RgbColor::new(0x66, 0x37, 0x0A),
        presence: RgbColor::new(0x24, 0x4C, 0x32),
    };

    /// All 4 locked Chairside palettes.
    pub const ALL: [Self; 4] = [
        Self::WARM_DARK,
        Self::WARM_PAPER,
        Self::WARM_DARK_HIGH_CONTRAST,
        Self::WARM_PAPER_HIGH_CONTRAST,
    ];

    /// Resolves the palette for `(paper_mode, high_contrast)`.
    #[must_use]
    pub const fn resolve(paper_mode: bool, high_contrast: bool) -> Self {
        match (paper_mode, high_contrast) {
            (false, false) => Self::WARM_DARK,
            (true, false) => Self::WARM_PAPER,
            (false, true) => Self::WARM_DARK_HIGH_CONTRAST,
            (true, true) => Self::WARM_PAPER_HIGH_CONTRAST,
        }
    }

    /// Returns all 10 colors in this palette for WCAG contrast and warmth verification.
    #[must_use]
    pub const fn all_colors(self) -> [RgbColor; 10] {
        [
            self.canvas,
            self.card,
            self.well,
            self.border,
            self.control_border,
            self.primary_text,
            self.secondary_text,
            self.sage,
            self.amber,
            self.presence,
        ]
    }
}

/// One plain-English glossary definition in `assets/clinical/clinical_terms.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClinicalTermEntry {
    pub term: String,
    pub priority: u8,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patterns: Vec<String>,
    pub definition: String,
}

/// Top-level clinical glossary catalog (`assets/clinical/clinical_terms.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClinicalTermsCatalog {
    pub version: u32,
    pub terms: Vec<ClinicalTermEntry>,
}
