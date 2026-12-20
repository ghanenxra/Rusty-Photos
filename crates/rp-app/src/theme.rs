//! Single source of truth for RustyPhotos soft, borderless, layered Fluent design tokens.
//!
//! Surfaces are separated by gentle tonal steps and soft shadows rather than 1 px outlines.
//! Accent (muted sage / soft green) is reserved for small elements: slider fill, focus ring,
//! checkmarks, the 3 px active sidebar pill indicator, and small badges.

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
pub const SPACE_5: f32 = 20.0;
pub const SPACE_6: f32 = 24.0;

// Shared layout metrics
pub const CONTROL_H: f32 = 32.0;
pub const TOOLBAR_H: f32 = 52.0;
pub const SIDEBAR_W: f32 = 228.0;
pub const ICON_SIZE: f32 = 16.0;
pub const FOCUS_RING_W: f32 = 2.0;
pub const SECTION_HEADER_H: f32 = 32.0;
pub const ALBUM_CARD_W: f32 = 196.0;
pub const INSPECTOR_W: f32 = 280.0;
pub const SETTINGS_MAX_W: f32 = 720.0;

// Corner radii (controls 10, cards 14, thumbs 6, pills full)
pub const RADIUS_THUMB: f32 = 6.0;
pub const RADIUS_CONTROL: f32 = 10.0;
pub const RADIUS_CARD: f32 = 14.0;
pub const RADIUS_CHECK: f32 = 5.0;
pub const RADIUS_PILL: u8 = 99;

// Interaction motion (140 ms ease-out)
pub const TRANSITION_SECS: f32 = 0.14;

// Typography scale (weights 400 regular and 600 semibold only)
pub const FONT_CAPTION: f32 = 11.0;
pub const FONT_SECONDARY: f32 = 12.0;
pub const FONT_BODY: f32 = 13.0;
pub const FONT_SECTION: f32 = 15.0;
pub const FONT_TITLE: f32 = 24.0;

/// Name of the registered semibold font family (weight 600).
pub const FONT_SEMIBOLD: &str = "rp_semibold";

/// Resolved semantic color roles used across every view, component, and icon.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub bg: Color32,
    pub bg_sidebar: Color32,
    pub content_surface: Color32,
    pub card: Color32,
    pub control_fill: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub focus_hairline: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_caption: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_check: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub destructive_bg: Color32,
    pub destructive_bg_hover: Color32,
    pub destructive_text: Color32,
    pub badge_bg: Color32,
    pub badge_text: Color32,
    pub scrim: Color32,
    pub placeholder: Color32,
    pub card_shadow: Color32,
}

impl Palette {
    /// Soft layered dark theme (no pure black, no pure white, muted sage accent).
    pub fn dark() -> Self {
        Self {
            is_dark: true,
            bg: Color32::from_rgb(0x15, 0x15, 0x17),
            bg_sidebar: Color32::from_rgb(0x1b, 0x1b, 0x1e),
            content_surface: Color32::from_rgb(0x1f, 0x1f, 0x23),
            card: Color32::from_rgb(0x26, 0x26, 0x2b),
            control_fill: Color32::from_rgb(0x26, 0x26, 0x2b),
            hover: Color32::from_rgb(0x2d, 0x2d, 0x33),
            selected: Color32::from_rgb(0x34, 0x34, 0x3b),
            focus_hairline: Color32::from_rgba_unmultiplied(0xe4, 0xe4, 0xe7, 0x14), // ~8%
            text_primary: Color32::from_rgb(0xe4, 0xe4, 0xe7),
            text_secondary: Color32::from_rgb(0xa1, 0xa1, 0xaa),
            text_caption: Color32::from_rgb(0x90, 0x90, 0x9a),
            accent: Color32::from_rgb(0x6f, 0xa9, 0x8a),
            accent_hover: Color32::from_rgb(0x80, 0xb8, 0x9a),
            accent_check: Color32::from_rgb(0x15, 0x1d, 0x18),
            success: Color32::from_rgb(0x6f, 0xa9, 0x8a),
            warning: Color32::from_rgb(0xd8, 0xb1, 0x6a),
            destructive_bg: Color32::from_rgba_unmultiplied(0xd6, 0x5c, 0x5c, 0x28),
            destructive_bg_hover: Color32::from_rgba_unmultiplied(0xd6, 0x5c, 0x5c, 0x3c),
            destructive_text: Color32::from_rgb(0xe8, 0x95, 0x95),
            badge_bg: Color32::from_rgba_unmultiplied(0x15, 0x15, 0x17, 0xc8),
            badge_text: Color32::from_rgb(0xe4, 0xe4, 0xe7),
            scrim: Color32::from_rgba_unmultiplied(0x10, 0x10, 0x12, 0xe8),
            placeholder: Color32::from_rgb(0x26, 0x26, 0x2b),
            card_shadow: Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 0x40), // 25%
        }
    }

    /// Soft warm beige light theme with shadow-lifted cards and muted forest green accent.
    pub fn light() -> Self {
        Self {
            is_dark: false,
            bg: Color32::from_rgb(0xf2, 0xee, 0xe6),
            bg_sidebar: Color32::from_rgb(0xec, 0xe7, 0xdd),
            content_surface: Color32::from_rgb(0xf4, 0xf0, 0xe8),
            card: Color32::from_rgb(0xfa, 0xf8, 0xf3),
            control_fill: Color32::from_rgb(0xec, 0xe7, 0xdd),
            hover: Color32::from_rgb(0xe6, 0xe0, 0xd4),
            selected: Color32::from_rgb(0xde, 0xd8, 0xcb),
            focus_hairline: Color32::from_rgba_unmultiplied(0x2a, 0x33, 0x2d, 0x14), // ~8%
            text_primary: Color32::from_rgb(0x2a, 0x33, 0x2d),
            text_secondary: Color32::from_rgb(0x5c, 0x67, 0x5f),
            text_caption: Color32::from_rgb(0x60, 0x6b, 0x63),
            accent: Color32::from_rgb(0x3b, 0x73, 0x55),
            accent_hover: Color32::from_rgb(0x31, 0x62, 0x47),
            accent_check: Color32::from_rgb(0xfa, 0xf8, 0xf3),
            success: Color32::from_rgb(0x3b, 0x73, 0x55),
            warning: Color32::from_rgb(0x8e, 0x5b, 0x14),
            destructive_bg: Color32::from_rgba_unmultiplied(0xb4, 0x38, 0x30, 0x1c),
            destructive_bg_hover: Color32::from_rgba_unmultiplied(0xb4, 0x38, 0x30, 0x2c),
            destructive_text: Color32::from_rgb(0x9a, 0x2c, 0x25),
            badge_bg: Color32::from_rgba_unmultiplied(0x1f, 0x25, 0x21, 0xc4),
            badge_text: Color32::from_rgb(0xfa, 0xf8, 0xf3),
            scrim: Color32::from_rgba_unmultiplied(0x1f, 0x24, 0x20, 0xd8),
            placeholder: Color32::from_rgb(0xe6, 0xe0, 0xd4),
            card_shadow: Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 0x14), // 8%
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

    /// Return a palette variant whose resting control fill stays one tone above a raised card.
    pub fn on_card(&self) -> Self {
        if self.is_dark {
            Self {
                control_fill: self.hover,
                hover: self.selected,
                ..*self
            }
        } else {
            *self
        }
    }

    /// Standard card elevation shadow (blur 24, y-offset 4, 25% dark / 8% light black).
    pub fn card_elevation(&self) -> egui::epaint::Shadow {
        egui::epaint::Shadow {
            offset: [0, 4],
            blur: 24,
            spread: 0,
            color: self.card_shadow,
        }
    }

    /// Smoothly interpolate two colors using a 0..=1 animation factor.
    pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
        let t = t.clamp(0.0, 1.0);
        let lerp = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
        Color32::from_rgba_unmultiplied(
            lerp(a.r(), b.r()),
            lerp(a.g(), b.g()),
            lerp(a.b(), b.b()),
            lerp(a.a(), b.a()),
        )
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

    /// Apply this borderless, tone-layered palette to an egui context.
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
        visuals.panel_fill = self.content_surface;
        visuals.window_fill = self.card;
        visuals.extreme_bg_color = self.control_fill;
        visuals.faint_bg_color = self.bg_sidebar;
        visuals.override_text_color = Some(self.text_primary);
        visuals.hyperlink_color = self.accent;
        visuals.warn_fg_color = self.warning;
        visuals.error_fg_color = self.destructive_text;
        visuals.selection.bg_fill = self.selected;
        visuals.selection.stroke = Stroke::new(FOCUS_RING_W, self.accent);
        visuals.window_corner_radius = CornerRadius::same(RADIUS_CARD as u8);
        visuals.window_stroke = Stroke::NONE;
        visuals.popup_shadow = self.card_elevation();
        visuals.window_shadow = self.card_elevation();

        // Borderless resting widgets separated by tonal steps.
        visuals.widgets.noninteractive.bg_fill = self.card;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(RADIUS_CONTROL as u8);

        visuals.widgets.inactive.bg_fill = self.control_fill;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.widgets.inactive.corner_radius = CornerRadius::same(RADIUS_CONTROL as u8);

        visuals.widgets.hovered.bg_fill = self.hover;
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        visuals.widgets.hovered.corner_radius = CornerRadius::same(RADIUS_CONTROL as u8);

        visuals.widgets.active.bg_fill = self.selected;
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.active.bg_stroke = Stroke::new(FOCUS_RING_W, self.accent);
        visuals.widgets.active.corner_radius = CornerRadius::same(RADIUS_CONTROL as u8);

        visuals.widgets.open.bg_fill = self.selected;
        visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.open.bg_stroke = Stroke::NONE;
        visuals.widgets.open.corner_radius = CornerRadius::same(RADIUS_CONTROL as u8);

        style.visuals = visuals;
        ctx.set_style(style);
    }

    /// Sync the native Windows 11 title bar dark/light mode, caption color, text color, and border.
    pub fn apply_window_chrome(&self, frame: &eframe::Frame) {
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            use windows::Win32::Foundation::HWND;
            use windows::Win32::Graphics::Dwm::{
                DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_COLOR_NONE,
                DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
            };

            let Ok(handle) = frame.window_handle() else {
                return;
            };
            let RawWindowHandle::Win32(win32) = handle.as_raw() else {
                return;
            };
            let hwnd = HWND(win32.hwnd.get() as *mut _);
            let dark: i32 = i32::from(self.is_dark);
            let caption = to_colorref(self.bg);
            let text = to_colorref(self.text_primary);
            let no_border: u32 = DWMWA_COLOR_NONE;

            unsafe {
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    &dark as *const i32 as *const _,
                    std::mem::size_of::<i32>() as u32,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_CAPTION_COLOR,
                    &caption as *const u32 as *const _,
                    std::mem::size_of::<u32>() as u32,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_TEXT_COLOR,
                    &text as *const u32 as *const _,
                    std::mem::size_of::<u32>() as u32,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_BORDER_COLOR,
                    &no_border as *const u32 as *const _,
                    std::mem::size_of::<u32>() as u32,
                );
            }
        }
        #[cfg(not(windows))]
        {
            let _ = frame;
        }
    }
}

#[cfg(windows)]
fn to_colorref(c: Color32) -> u32 {
    u32::from(c.r()) | (u32::from(c.g()) << 8) | (u32::from(c.b()) << 16)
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
