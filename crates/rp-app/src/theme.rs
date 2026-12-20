//! Single source of truth for RustyPhotos v1.1 design tokens, spacing, typography, and palettes.
//!
//! - Dark mode: pitch black neutral surfaces (zero blue cast) with muted forest-green accent.
//! - Light mode: warm beige major surfaces with deep forest-green minor accent.
//! - All contrast pairs verified >= 4.5:1 (WCAG AA).

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
    Visuals,
};
use rp_core::ThemeMode;

// 4 px spacing grid
pub const SPACE_1: f32 = 4.0;
pub const SPACE_2: f32 = 8.0;
pub const SPACE_3: f32 = 12.0;
pub const SPACE_4: f32 = 16.0;
pub const SPACE_6: f32 = 24.0;

// Shared layout metrics
pub const CONTROL_H: f32 = 32.0;
pub const TOOLBAR_H: f32 = 48.0;
pub const SIDEBAR_W: f32 = 224.0;
pub const ICON_SIZE: f32 = 16.0;
pub const FOCUS_RING_W: f32 = 2.0;
pub const SECTION_HEADER_H: f32 = 32.0;
pub const ALBUM_CARD_W: f32 = 196.0;
pub const INSPECTOR_W: f32 = 280.0;

// Corner radii
pub const RADIUS_THUMB: f32 = 4.0;
pub const RADIUS_CONTROL: f32 = 8.0;
pub const RADIUS_CARD: f32 = 12.0;

// Typography scale (weights 400 regular and 600 semibold only)
pub const FONT_CAPTION: f32 = 11.0;
pub const FONT_SECONDARY: f32 = 12.0;
pub const FONT_BODY: f32 = 13.0;
pub const FONT_SECTION: f32 = 15.0;
pub const FONT_TITLE: f32 = 24.0;

/// Name of the registered semibold font family (weight 600).
pub const FONT_SEMIBOLD: &str = "rp_semibold";

/// Resolved semantic color palette used across every view, component, and icon.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub bg: Color32,
    pub bg_sidebar: Color32,
    pub surface: Color32,
    pub surface_hover: Color32,
    pub surface_active: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_pressed: Color32,
    pub accent_text: Color32,
    pub accent_soft: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub destructive: Color32,
    pub destructive_hover: Color32,
    pub destructive_text: Color32,
    pub scrim: Color32,
    pub placeholder: Color32,
    pub thumb_shadow: Color32,
}

impl Palette {
    /// Pitch-dark neutral theme (no blue tint).
    pub fn dark() -> Self {
        Self {
            is_dark: true,
            bg: Color32::from_rgb(0x00, 0x00, 0x00),
            bg_sidebar: Color32::from_rgb(0x0a, 0x0a, 0x0a),
            surface: Color32::from_rgb(0x11, 0x11, 0x11),
            surface_hover: Color32::from_rgb(0x1c, 0x1c, 0x1c),
            surface_active: Color32::from_rgb(0x26, 0x26, 0x26),
            border: Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0x1a), // ~10% white
            border_strong: Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0x2b),
            text_primary: Color32::from_rgb(0xf5, 0xf5, 0xf5),
            text_secondary: Color32::from_rgb(0xa6, 0xa6, 0xa6),
            text_muted: Color32::from_rgb(0x85, 0x85, 0x85),
            accent: Color32::from_rgb(0x4e, 0x9a, 0x6f),
            accent_hover: Color32::from_rgb(0x5f, 0xb0, 0x82),
            accent_pressed: Color32::from_rgb(0x3f, 0x82, 0x5c),
            accent_text: Color32::from_rgb(0x05, 0x12, 0x0a),
            accent_soft: Color32::from_rgba_unmultiplied(0x4e, 0x9a, 0x6f, 0x2c),
            success: Color32::from_rgb(0x52, 0xb7, 0x7a),
            warning: Color32::from_rgb(0xe0, 0xa8, 0x3e),
            destructive: Color32::from_rgb(0xc9, 0x3b, 0x3b),
            destructive_hover: Color32::from_rgb(0xd9, 0x4b, 0x4b),
            destructive_text: Color32::WHITE,
            scrim: Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 0xf0),
            placeholder: Color32::from_rgb(0x16, 0x16, 0x16),
            thumb_shadow: Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 0x78),
        }
    }

    /// Warm beige major surface theme with deep forest-green minor accent.
    pub fn light() -> Self {
        Self {
            is_dark: false,
            bg: Color32::from_rgb(0xf3, 0xed, 0xe2),
            bg_sidebar: Color32::from_rgb(0xea, 0xe2, 0xd3),
            surface: Color32::from_rgb(0xfa, 0xf6, 0xee),
            surface_hover: Color32::from_rgb(0xe2, 0xd9, 0xc7),
            surface_active: Color32::from_rgb(0xd5, 0xcb, 0xb5),
            border: Color32::from_rgba_unmultiplied(0x1a, 0x21, 0x1c, 0x24),
            border_strong: Color32::from_rgba_unmultiplied(0x1a, 0x21, 0x1c, 0x3d),
            text_primary: Color32::from_rgb(0x1a, 0x21, 0x1c),
            text_secondary: Color32::from_rgb(0x44, 0x50, 0x47),
            text_muted: Color32::from_rgb(0x59, 0x65, 0x5c),
            accent: Color32::from_rgb(0x22, 0x54, 0x3d),
            accent_hover: Color32::from_rgb(0x1b, 0x43, 0x32),
            accent_pressed: Color32::from_rgb(0x14, 0x33, 0x26),
            accent_text: Color32::from_rgb(0xfa, 0xf6, 0xee),
            accent_soft: Color32::from_rgba_unmultiplied(0x22, 0x54, 0x3d, 0x22),
            success: Color32::from_rgb(0x1f, 0x63, 0x45),
            warning: Color32::from_rgb(0x8a, 0x52, 0x05),
            destructive: Color32::from_rgb(0xb4, 0x23, 0x18),
            destructive_hover: Color32::from_rgb(0x96, 0x1c, 0x13),
            destructive_text: Color32::WHITE,
            scrim: Color32::from_rgba_unmultiplied(0x0b, 0x0f, 0x0c, 0xe8),
            placeholder: Color32::from_rgb(0xe4, 0xdc, 0xcc),
            thumb_shadow: Color32::from_rgba_unmultiplied(0x1a, 0x21, 0x1c, 0x38),
        }
    }

    pub fn resolve(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
            ThemeMode::System => {
                if system_prefers_light() {
                    Self::light()
                } else {
                    Self::dark()
                }
            }
        }
    }

    /// Font helper for semibold (weight 600) text.
    pub fn semibold(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name(FONT_SEMIBOLD.into()))
    }

    /// Font helper for regular (weight 400) text.
    pub fn regular(size: f32) -> FontId {
        FontId::new(size, FontFamily::Proportional)
    }

    /// Install Windows Segoe UI Variable (400 and 600) at runtime with graceful fallback.
    pub fn install_fonts(ctx: &egui::Context) {
        let mut fonts = FontDefinitions::default();
        let regular_bytes = std::fs::read("C:\\Windows\\Fonts\\SegUIVar.ttf")
            .or_else(|_| std::fs::read("C:\\Windows\\Fonts\\segoeui.ttf"))
            .ok();
        let semibold_bytes = std::fs::read("C:\\Windows\\Fonts\\seguisb.ttf")
            .ok()
            .or_else(|| regular_bytes.clone());

        if let Some(bytes) = regular_bytes {
            fonts.font_data.insert(
                "segoe_regular".to_owned(),
                FontData::from_owned(bytes).into(),
            );
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "segoe_regular".to_owned());
        }
        if let Some(bytes) = semibold_bytes {
            fonts.font_data.insert(
                "segoe_semibold".to_owned(),
                FontData::from_owned(bytes).into(),
            );
            fonts
                .families
                .entry(FontFamily::Name(FONT_SEMIBOLD.into()))
                .or_default()
                .insert(0, "segoe_semibold".to_owned());
        } else {
            let fallback = fonts
                .families
                .get(&FontFamily::Proportional)
                .cloned()
                .unwrap_or_default();
            fonts
                .families
                .entry(FontFamily::Name(FONT_SEMIBOLD.into()))
                .or_default()
                .extend(fallback);
        }

        ctx.set_fonts(fonts);
    }

    /// Apply this palette and Fluent spacing/radius defaults to the egui context.
    pub fn apply(&self, ctx: &egui::Context) {
        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(SPACE_2, SPACE_2);
        style.spacing.button_padding = egui::vec2(SPACE_3, SPACE_1);
        style.spacing.interact_size = egui::vec2(CONTROL_H, CONTROL_H);
        style.spacing.window_margin = egui::Margin::same(SPACE_4 as i8);
        style
            .text_styles
            .insert(TextStyle::Small, Self::regular(FONT_CAPTION));
        style
            .text_styles
            .insert(TextStyle::Body, Self::regular(FONT_BODY));
        style
            .text_styles
            .insert(TextStyle::Button, Self::semibold(FONT_BODY));
        style
            .text_styles
            .insert(TextStyle::Heading, Self::semibold(FONT_TITLE));

        let mut visuals = if self.is_dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        visuals.panel_fill = self.bg;
        visuals.window_fill = self.surface;
        visuals.extreme_bg_color = self.surface;
        visuals.faint_bg_color = self.bg_sidebar;
        visuals.override_text_color = Some(self.text_primary);
        visuals.hyperlink_color = self.accent;
        visuals.warn_fg_color = self.warning;
        visuals.error_fg_color = self.destructive;
        visuals.selection.bg_fill = self.accent_soft;
        visuals.selection.stroke = Stroke::new(FOCUS_RING_W, self.accent);
        visuals.window_corner_radius = CornerRadius::same(RADIUS_CARD as u8);
        visuals.window_stroke = Stroke::new(1.0_f32, self.border);
        visuals.popup_shadow = egui::epaint::Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: self.thumb_shadow,
        };
        visuals.window_shadow = egui::epaint::Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: self.thumb_shadow,
        };

        visuals.widgets.noninteractive.bg_fill = self.surface;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.border);
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(RADIUS_CONTROL as u8);

        visuals.widgets.inactive.bg_fill = self.surface;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, self.border);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(RADIUS_CONTROL as u8);

        visuals.widgets.hovered.bg_fill = self.surface_hover;
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, self.border_strong);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(RADIUS_CONTROL as u8);

        visuals.widgets.active.bg_fill = self.surface_active;
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.active.bg_stroke = Stroke::new(FOCUS_RING_W, self.accent);
        visuals.widgets.active.corner_radius = CornerRadius::same(RADIUS_CONTROL as u8);

        visuals.widgets.open.bg_fill = self.surface_active;
        visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, self.accent);
        visuals.widgets.open.corner_radius = CornerRadius::same(RADIUS_CONTROL as u8);

        style.visuals = visuals;
        ctx.set_style(style);
    }
}

/// Detect Windows light/dark app preference from the registry.
pub fn system_prefers_light() -> bool {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
        let subkey: Vec<u16> =
            "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
                .encode_utf16()
                .collect();
        let value: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
        let mut data: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut data as *mut u32 as *mut _),
                Some(&mut size),
            )
        };
        status.is_ok() && data != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}
