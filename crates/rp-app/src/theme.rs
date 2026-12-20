//! Semantic design tokens for Dark, Light, and System themes.
//!
//! Palette keeps surfaces off-black / warm-white with a single steel-blue accent and full
//! hairline borders (zero single-side colored accent strips).

use egui::{Color32, CornerRadius, Stroke, Visuals};
use rp_core::ThemeMode;

/// Resolved semantic color palette used across every view and custom icon.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub bg_canvas: Color32,
    pub bg_sidebar: Color32,
    pub bg_surface: Color32,
    pub bg_elevated: Color32,
    pub bg_hover: Color32,
    pub bg_selected: Color32,
    pub border: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_text: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub destructive: Color32,
    pub scrim: Color32,
    pub placeholder: Color32,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            is_dark: true,
            bg_canvas: Color32::from_rgb(0x11, 0x13, 0x17),
            bg_sidebar: Color32::from_rgb(0x16, 0x19, 0x1f),
            bg_surface: Color32::from_rgb(0x1b, 0x1f, 0x27),
            bg_elevated: Color32::from_rgb(0x23, 0x28, 0x33),
            bg_hover: Color32::from_rgb(0x27, 0x2d, 0x3a),
            bg_selected: Color32::from_rgb(0x1e, 0x32, 0x4f),
            border: Color32::from_rgb(0x2c, 0x32, 0x40),
            text_primary: Color32::from_rgb(0xe8, 0xea, 0xee),
            text_secondary: Color32::from_rgb(0xa8, 0xb0, 0xbe),
            text_muted: Color32::from_rgb(0x7c, 0x85, 0x96),
            accent: Color32::from_rgb(0x4f, 0x8e, 0xf7),
            accent_hover: Color32::from_rgb(0x66, 0x9f, 0xf9),
            accent_text: Color32::from_rgb(0x0b, 0x12, 0x20),
            success: Color32::from_rgb(0x3f, 0xb9, 0x7b),
            warning: Color32::from_rgb(0xe0, 0xa8, 0x3e),
            destructive: Color32::from_rgb(0xe0, 0x52, 0x52),
            scrim: Color32::from_rgba_unmultiplied(0x0a, 0x0c, 0x10, 0xe6),
            placeholder: Color32::from_rgb(0x1e, 0x22, 0x2b),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            bg_canvas: Color32::from_rgb(0xf6, 0xf5, 0xf2),
            bg_sidebar: Color32::from_rgb(0xee, 0xec, 0xe6),
            bg_surface: Color32::from_rgb(0xff, 0xff, 0xff),
            bg_elevated: Color32::from_rgb(0xf0, 0xee, 0xe9),
            bg_hover: Color32::from_rgb(0xe5, 0xe2, 0xda),
            bg_selected: Color32::from_rgb(0xda, 0xe6, 0xfb),
            border: Color32::from_rgb(0xd4, 0xd0, 0xc7),
            text_primary: Color32::from_rgb(0x17, 0x19, 0x1d),
            text_secondary: Color32::from_rgb(0x4b, 0x52, 0x5e),
            text_muted: Color32::from_rgb(0x68, 0x70, 0x7d),
            accent: Color32::from_rgb(0x25, 0x63, 0xeb),
            accent_hover: Color32::from_rgb(0x1d, 0x4e, 0xd8),
            accent_text: Color32::from_rgb(0xff, 0xff, 0xff),
            success: Color32::from_rgb(0x16, 0x80, 0x4d),
            warning: Color32::from_rgb(0xa1, 0x62, 0x07),
            destructive: Color32::from_rgb(0xc6, 0x28, 0x28),
            scrim: Color32::from_rgba_unmultiplied(0x11, 0x13, 0x17, 0xdc),
            placeholder: Color32::from_rgb(0xe7, 0xe4, 0xdc),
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

    /// Apply this palette to an egui context once per theme change.
    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = if self.is_dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        visuals.panel_fill = self.bg_canvas;
        visuals.window_fill = self.bg_surface;
        visuals.extreme_bg_color = self.bg_elevated;
        visuals.faint_bg_color = self.bg_sidebar;
        visuals.override_text_color = Some(self.text_primary);
        visuals.hyperlink_color = self.accent;
        visuals.warn_fg_color = self.warning;
        visuals.error_fg_color = self.destructive;
        visuals.selection.bg_fill = self.bg_selected;
        visuals.selection.stroke = Stroke::new(1.0_f32, self.accent);
        visuals.window_corner_radius = CornerRadius::same(10);
        visuals.window_stroke = Stroke::new(1.0_f32, self.border);

        visuals.widgets.noninteractive.bg_fill = self.bg_surface;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.border);
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

        visuals.widgets.inactive.bg_fill = self.bg_elevated;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, self.border);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

        visuals.widgets.hovered.bg_fill = self.bg_hover;
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, self.accent_hover);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

        visuals.widgets.active.bg_fill = self.bg_selected;
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, self.accent);
        visuals.widgets.active.corner_radius = CornerRadius::same(6);

        ctx.set_visuals(visuals);
    }
}

/// Detect Windows light/dark app preference from the registry without external crates.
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
