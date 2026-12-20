use gpui::{Hsla, rgb, rgba};

/// Visual theme tokens for adobesucks — restrained neutral graphite (Dark) & paper (Light).
/// Color is intentionally muted and reserved strictly for genuine status/destructive cues.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub is_dark: bool,
    pub bg_app: Hsla,
    pub bg_canvas: Hsla,
    pub bg_surface: Hsla,
    pub bg_surface_elevated: Hsla,
    pub bg_hover: Hsla,
    pub bg_active: Hsla,
    pub border: Hsla,
    pub border_subtle: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    /// Restrained interactive accent (muted slate-blue for focus/selection rings).
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_soft: Hsla,
    /// Restrained brand/selection highlight (neutral high-contrast in chrome, subtle crimson only where needed).
    pub brand: Hsla,
    pub brand_soft: Hsla,
    pub success: Hsla,
    pub success_soft: Hsla,
    pub warning: Hsla,
    pub warning_soft: Hsla,
    pub danger: Hsla,
    pub danger_soft: Hsla,
    pub badge_bg: Hsla,
    pub shadow_overlay: Hsla,
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            is_dark: true,
            // Pure neutral graphite (zero blue/purple cast)
            bg_app: rgb(0x161618).into(),
            bg_canvas: rgb(0x111113).into(),
            bg_surface: rgb(0x1C1C1F).into(),
            bg_surface_elevated: rgb(0x242428).into(),
            bg_hover: rgba(0xFFFFFF0B).into(),
            bg_active: rgba(0xFFFFFF16).into(),
            border: rgba(0xFFFFFF14).into(),
            border_subtle: rgba(0xFFFFFF0A).into(),
            text_primary: rgb(0xEAEAEF).into(),
            text_secondary: rgb(0xB4B4BC).into(),
            text_muted: rgb(0x76767F).into(),
            // Desaturated, calm native macOS-like tones
            accent: rgb(0x6B8EC9).into(),
            accent_hover: rgb(0x5A7DB8).into(),
            accent_soft: rgba(0x6B8EC91C).into(),
            brand: rgb(0xD4D4DA).into(),
            brand_soft: rgba(0xFFFFFF14).into(),
            success: rgb(0x5FA882).into(),
            success_soft: rgba(0x5FA8821A).into(),
            warning: rgb(0xC99A4E).into(),
            warning_soft: rgba(0xC99A4E1A).into(),
            danger: rgb(0xC96262).into(),
            danger_soft: rgba(0xC962621A).into(),
            badge_bg: rgba(0xFFFFFF10).into(),
            shadow_overlay: rgba(0x00000099).into(),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            bg_app: rgb(0xF2F2F4).into(),
            bg_canvas: rgb(0xE5E5E8).into(),
            bg_surface: rgb(0xFAFAFB).into(),
            bg_surface_elevated: rgb(0xFFFFFF).into(),
            bg_hover: rgba(0x00000009).into(),
            bg_active: rgba(0x00000012).into(),
            border: rgba(0x00000016).into(),
            border_subtle: rgba(0x0000000C).into(),
            text_primary: rgb(0x18181B).into(),
            text_secondary: rgb(0x4A4A52).into(),
            text_muted: rgb(0x7A7A85).into(),
            accent: rgb(0x3B66B0).into(),
            accent_hover: rgb(0x2E5496).into(),
            accent_soft: rgba(0x3B66B016).into(),
            brand: rgb(0x27272A).into(),
            brand_soft: rgba(0x0000000F).into(),
            success: rgb(0x2E7D57).into(),
            success_soft: rgba(0x2E7D5714).into(),
            warning: rgb(0x9A6B26).into(),
            warning_soft: rgba(0x9A6B2614).into(),
            danger: rgb(0xB44343).into(),
            danger_soft: rgba(0xB4434314).into(),
            badge_bg: rgba(0x0000000D).into(),
            shadow_overlay: rgba(0x00000055).into(),
        }
    }
}
