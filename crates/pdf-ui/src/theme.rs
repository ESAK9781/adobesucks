use gpui::{Hsla, rgb, rgba};

/// Visual theme tokens for fuckadobe (Obsidian & Crimson Dark + Crisp Light modes).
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
    /// Primary interactive accent (cool cobalt for selections/forms/focus).
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_soft: Hsla,
    /// Signature fuckadobe crimson brand accent.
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
            bg_app: rgb(0x0D0E12).into(),
            bg_canvas: rgb(0x13151B).into(),
            bg_surface: rgb(0x171920).into(),
            bg_surface_elevated: rgb(0x1F222C).into(),
            bg_hover: rgba(0xFFFFFF0D).into(),
            bg_active: rgba(0xFFFFFF17).into(),
            border: rgba(0xFFFFFF14).into(),
            border_subtle: rgba(0xFFFFFF0A).into(),
            text_primary: rgb(0xF4F4F6).into(),
            text_secondary: rgb(0xC2C6D1).into(),
            text_muted: rgb(0x7B8191).into(),
            accent: rgb(0x3B82F6).into(),
            accent_hover: rgb(0x2563EB).into(),
            accent_soft: rgba(0x3B82F622).into(),
            brand: rgb(0xF43F5E).into(),
            brand_soft: rgba(0xE11D4824).into(),
            success: rgb(0x10B981).into(),
            success_soft: rgba(0x10B98122).into(),
            warning: rgb(0xF59E0B).into(),
            warning_soft: rgba(0xF59E0B22).into(),
            danger: rgb(0xEF4444).into(),
            danger_soft: rgba(0xEF444424).into(),
            badge_bg: rgba(0xFFFFFF12).into(),
            shadow_overlay: rgba(0x000000A8).into(),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            bg_app: rgb(0xF1F3F7).into(),
            bg_canvas: rgb(0xE6E9F0).into(),
            bg_surface: rgb(0xFFFFFF).into(),
            bg_surface_elevated: rgb(0xF8F9FB).into(),
            bg_hover: rgba(0x0F172A0A).into(),
            bg_active: rgba(0x0F172A14).into(),
            border: rgba(0x0F172A18).into(),
            border_subtle: rgba(0x0F172A0D).into(),
            text_primary: rgb(0x0F1117).into(),
            text_secondary: rgb(0x3B404E).into(),
            text_muted: rgb(0x6B7280).into(),
            accent: rgb(0x2563EB).into(),
            accent_hover: rgb(0x1D4ED8).into(),
            accent_soft: rgba(0x2563EB1A).into(),
            brand: rgb(0xE11D48).into(),
            brand_soft: rgba(0xE11D481A).into(),
            success: rgb(0x059669).into(),
            success_soft: rgba(0x0596691A).into(),
            warning: rgb(0xD97706).into(),
            warning_soft: rgba(0xD977061A).into(),
            danger: rgb(0xDC2626).into(),
            danger_soft: rgba(0xDC26261A).into(),
            badge_bg: rgba(0x0F172A0F).into(),
            shadow_overlay: rgba(0x0F172A66).into(),
        }
    }
}
