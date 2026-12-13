//! Built-in advance widths (1/1000 em, from the Adobe core-14 AFMs) for the standard fonts
//! when a PDF font dictionary carries no `/Widths`. Covers ASCII 32..=126; other codes use a
//! typical average. Italic/oblique variants share the upright widths (exact for Helvetica
//! and Courier, a close approximation for Times).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StdFont {
    Helvetica,
    HelveticaBold,
    Times,
    TimesBold,
    Courier,
}

const TIMES: [u16; 95] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, // 32-47
    500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, // 48-63
    921, 722, 667, 667, 722, 611, 556, 722, 722, 333, 389, 722, 611, 889, 722, 722, // 64-79
    556, 722, 667, 556, 611, 722, 722, 944, 722, 722, 611, 333, 278, 333, 469, 500, // 80-95
    333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500, 278, 778, 500, 500, // 96-111
    500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541, // 112-126
];

const TIMES_BOLD: [u16; 95] = [
    250, 333, 555, 500, 500, 1000, 833, 278, 333, 333, 500, 570, 250, 333, 250, 278, // 32-47
    500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500, // 48-63
    930, 722, 667, 722, 722, 667, 611, 778, 778, 389, 500, 778, 667, 944, 722, 778, // 64-79
    611, 778, 722, 556, 667, 722, 722, 1000, 722, 722, 667, 333, 278, 333, 581, 500, // 80-95
    333, 500, 556, 444, 556, 444, 333, 500, 556, 278, 333, 556, 278, 833, 556, 500, // 96-111
    556, 556, 444, 389, 333, 556, 500, 722, 500, 500, 444, 394, 220, 394, 520, // 112-126
];

const HELVETICA_BOLD: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, // 32-47
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, // 48-63
    975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, // 64-79
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556, // 80-95
    333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, // 96-111
    611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584, // 112-126
];

impl StdFont {
    /// Recognise a standard / metric-compatible font from its `/BaseFont` (subset prefix ignored).
    pub(crate) fn from_base_font(base: &str) -> Option<StdFont> {
        let mut s = base.to_ascii_lowercase();
        if s.len() > 7 && s.as_bytes()[6] == b'+' {
            s = s[7..].to_string();
        }
        let bold = s.contains("bold") || s.contains("black") || s.contains("heavy");
        if s.contains("courier") {
            Some(StdFont::Courier)
        } else if s.contains("times") {
            Some(if bold { StdFont::TimesBold } else { StdFont::Times })
        } else if s.contains("helvetica") || s.contains("arial") {
            Some(if bold { StdFont::HelveticaBold } else { StdFont::Helvetica })
        } else {
            None
        }
    }

    pub(crate) fn width(self, code: u32) -> f32 {
        let i = code.wrapping_sub(32) as usize;
        let t: &[u16; 95] = match self {
            StdFont::Courier => return 600.0,
            StdFont::Helvetica => return crate::pages::helvetica_code_width(code.min(255) as u8),
            StdFont::HelveticaBold => &HELVETICA_BOLD,
            StdFont::Times => &TIMES,
            StdFont::TimesBold => &TIMES_BOLD,
        };
        if i < 95 {
            f32::from(t[i])
        } else if matches!(self, StdFont::Times | StdFont::TimesBold) {
            500.0
        } else {
            556.0
        }
    }
}
