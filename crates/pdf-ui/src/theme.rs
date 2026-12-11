use gpui::{Hsla, rgb, rgba};

/// Visual theme tokens for UnbindPDF (Dark & Light modes).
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
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_soft: Hsla,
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
            bg_app: rgb(0x111317).into(),
            bg_canvas: rgb(0x181B22).into(),
            bg_surface: rgb(0x1D212A).into(),
            bg_surface_elevated: rgb(0x252A36).into(),
            bg_hover: rgb(0x2C3240).into(),
            bg_active: rgb(0x333B4D).into(),
            border: rgb(0x2E3545).into(),
            border_subtle: rgb(0x242A36).into(),
            text_primary: rgb(0xF1F5F9).into(),
            text_secondary: rgb(0xCBD5E1).into(),
            text_muted: rgb(0x8894A8).into(),
            accent: rgb(0x3B82F6).into(),
            accent_hover: rgb(0x2563EB).into(),
            accent_soft: rgba(0x3B82F626).into(),
            success: rgb(0x10B981).into(),
            success_soft: rgba(0x10B98126).into(),
            warning: rgb(0xF59E0B).into(),
            warning_soft: rgba(0xF59E0B26).into(),
            danger: rgb(0xEF4444).into(),
            danger_soft: rgba(0xEF444426).into(),
            badge_bg: rgb(0x2A3140).into(),
            shadow_overlay: rgba(0x00000099).into(),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            bg_app: rgb(0xF3F5F8).into(),
            bg_canvas: rgb(0xE2E6EE).into(),
            bg_surface: rgb(0xFFFFFF).into(),
            bg_surface_elevated: rgb(0xF8FAFC).into(),
            bg_hover: rgb(0xEEF2F7).into(),
            bg_active: rgb(0xE0E7F1).into(),
            border: rgb(0xCBD5E1).into(),
            border_subtle: rgb(0xE2E8F0).into(),
            text_primary: rgb(0x0F172A).into(),
            text_secondary: rgb(0x334155).into(),
            text_muted: rgb(0x64748B).into(),
            accent: rgb(0x2563EB).into(),
            accent_hover: rgb(0x1D4ED8).into(),
            accent_soft: rgba(0x2563EB1F).into(),
            success: rgb(0x059669).into(),
            success_soft: rgba(0x0596691F).into(),
            warning: rgb(0xD97706).into(),
            warning_soft: rgba(0xD977061F).into(),
            danger: rgb(0xDC2626).into(),
            danger_soft: rgba(0xDC26261F).into(),
            badge_bg: rgb(0xE2E8F0).into(),
            shadow_overlay: rgba(0x0F172A66).into(),
        }
    }
}
