//! Reusable Windows 11 Fluent-style controls sharing one height (32 px), radius (8 px),
//! focus ring (2 px accent), and all five interaction states (default, hover, pressed,
//! focused, disabled).

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Id, Rect, Response, Sense, Stroke, Ui};

use crate::icons::{self, Icon};
use crate::theme::{
    Palette, CONTROL_H, FOCUS_RING_W, FONT_BODY, FONT_CAPTION, ICON_SIZE, RADIUS_CONTROL, SPACE_1,
    SPACE_2, SPACE_3,
};

/// Visual intent for reusable pill/action buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Destructive,
}

/// Draw a 2 px accent focus ring around `rect` when `focused`.
fn paint_focus_ring(ui: &Ui, rect: Rect, focused: bool, pal: Palette) {
    if focused {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same((RADIUS_CONTROL + 1.0) as u8),
            Stroke::new(FOCUS_RING_W, pal.accent),
            egui::StrokeKind::Outside,
        );
    }
}

/// Reusable 32x32 rounded icon button with default, hover, pressed, focused, and disabled states.
pub fn icon_button(
    ui: &mut Ui,
    pal: Palette,
    id_salt: impl std::hash::Hash,
    icon: Icon,
    tooltip: &str,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(CONTROL_H, CONTROL_H), sense);
    let _ = id_salt;
    let bg = if !enabled {
        Color32::TRANSPARENT
    } else if resp.is_pointer_button_down_on() {
        pal.surface_active
    } else if resp.hovered() {
        pal.surface_hover
    } else {
        pal.surface
    };
    let fg = if !enabled {
        pal.text_muted
    } else {
        pal.text_primary
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(RADIUS_CONTROL as u8), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(RADIUS_CONTROL as u8),
        Stroke::new(
            1.0_f32,
            if resp.hovered() && enabled {
                pal.border_strong
            } else {
                pal.border
            },
        ),
        egui::StrokeKind::Inside,
    );
    paint_focus_ring(ui, rect, resp.has_focus(), pal);
    let icon_rect = Rect::from_center_size(rect.center(), vec2(ICON_SIZE, ICON_SIZE));
    icons::paint(ui.painter(), icon_rect, icon, fg);
    if !tooltip.is_empty() {
        resp.on_hover_text(tooltip)
    } else {
        resp
    }
}

/// Consistent 32 px action button respecting token intent (`Primary`, `Secondary`, `Destructive`).
pub fn action_button(
    ui: &mut Ui,
    pal: Palette,
    label: &str,
    leading: Option<Icon>,
    variant: ButtonVariant,
    enabled: bool,
) -> Response {
    let font = Palette::semibold(FONT_BODY);
    let text_w = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), pal.text_primary)
        .size()
        .x;
    let icon_w = if leading.is_some() {
        ICON_SIZE + SPACE_2
    } else {
        0.0
    };
    let width = (SPACE_3 * 2.0 + icon_w + text_w).max(64.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, CONTROL_H), sense);

    let (bg, fg, border) = match (variant, enabled) {
        (ButtonVariant::Primary, true) => (
            if resp.is_pointer_button_down_on() {
                pal.accent_pressed
            } else if resp.hovered() {
                pal.accent_hover
            } else {
                pal.accent
            },
            pal.accent_text,
            Color32::TRANSPARENT,
        ),
        (ButtonVariant::Destructive, true) => (
            if resp.is_pointer_button_down_on() || resp.hovered() {
                pal.destructive_hover
            } else {
                pal.destructive
            },
            pal.destructive_text,
            Color32::TRANSPARENT,
        ),
        (ButtonVariant::Secondary, true) => (
            if resp.is_pointer_button_down_on() {
                pal.surface_active
            } else if resp.hovered() {
                pal.surface_hover
            } else {
                pal.surface
            },
            pal.text_primary,
            if resp.hovered() {
                pal.border_strong
            } else {
                pal.border
            },
        ),
        (_, false) => (pal.surface, pal.text_muted, pal.border),
    };

    ui.painter()
        .rect_filled(rect, CornerRadius::same(RADIUS_CONTROL as u8), bg);
    if border != Color32::TRANSPARENT {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(RADIUS_CONTROL as u8),
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        );
    }
    paint_focus_ring(ui, rect, resp.has_focus(), pal);

    let mut x = rect.left() + SPACE_3;
    if let Some(ic) = leading {
        let ir = Rect::from_center_size(
            pos2(x + ICON_SIZE * 0.5, rect.center().y),
            vec2(ICON_SIZE, ICON_SIZE),
        );
        icons::paint(ui.painter(), ir, ic, fg);
        x += ICON_SIZE + SPACE_2;
    }
    ui.painter().text(
        pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );
    resp
}

/// Reusable 32 px search box with left magnifier SVG icon, placeholder, clear (X) button, and focus ring.
pub fn search_box(
    ui: &mut Ui,
    pal: Palette,
    text: &mut String,
    placeholder: &str,
    width: f32,
) -> bool {
    let w = width.max(120.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, CONTROL_H), Sense::hover());
    let edit_id = ui.id().with("rp_search_input");
    let has_text = !text.is_empty();
    let clear_w = if has_text { 26.0 } else { SPACE_2 };

    let bg = if ui.memory(|m| m.has_focus(edit_id)) {
        pal.surface
    } else if ui.rect_contains_pointer(rect) {
        pal.surface_hover
    } else {
        pal.surface
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(RADIUS_CONTROL as u8), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(RADIUS_CONTROL as u8),
        Stroke::new(
            1.0_f32,
            if ui.rect_contains_pointer(rect) {
                pal.border_strong
            } else {
                pal.border
            },
        ),
        egui::StrokeKind::Inside,
    );

    let icon_rect = Rect::from_center_size(
        pos2(rect.left() + SPACE_3 + 6.0, rect.center().y),
        vec2(ICON_SIZE, ICON_SIZE),
    );
    icons::paint(ui.painter(), icon_rect, Icon::Search, pal.text_muted);

    let input_rect = Rect::from_min_max(
        pos2(rect.left() + 34.0, rect.top() + 2.0),
        pos2(rect.right() - clear_w, rect.bottom() - 2.0),
    );
    let mut changed = false;
    let edit_resp = ui.allocate_new_ui(egui::UiBuilder::new().max_rect(input_rect), |ui| {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let r = ui.add(
                egui::TextEdit::singleline(text)
                    .id(edit_id)
                    .frame(false)
                    .font(Palette::regular(FONT_BODY))
                    .text_color(pal.text_primary)
                    .hint_text(egui::RichText::new(placeholder).color(pal.text_muted))
                    .desired_width(input_rect.width()),
            );
            changed = r.changed();
            r
        })
        .inner
    });
    paint_focus_ring(ui, rect, edit_resp.inner.has_focus(), pal);

    if has_text {
        let clr_rect =
            Rect::from_center_size(pos2(rect.right() - 15.0, rect.center().y), vec2(20.0, 20.0));
        let clr_resp = ui.interact(clr_rect, ui.id().with("rp_search_clear"), Sense::click());
        if clr_resp.hovered() {
            ui.painter()
                .rect_filled(clr_rect, CornerRadius::same(6), pal.surface_active);
        }
        icons::paint(
            ui.painter(),
            clr_rect.shrink(4.0),
            Icon::Close,
            pal.text_secondary,
        );
        if clr_resp.clicked() {
            text.clear();
            changed = true;
        }
    }

    changed
}

/// Reusable 32 px dropdown button with optional leading icon, chevron-down icon, and checkmarked popup menu.
pub fn dropdown_button(
    ui: &mut Ui,
    pal: Palette,
    id_salt: &str,
    leading: Option<Icon>,
    options: &[&str],
    selected: usize,
) -> Option<usize> {
    let label = options.get(selected).copied().unwrap_or("");
    let font = Palette::regular(FONT_BODY);
    let label_w = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), pal.text_primary)
        .size()
        .x;
    let lead_w = if leading.is_some() {
        ICON_SIZE + SPACE_2
    } else {
        0.0
    };
    let width = SPACE_3 + lead_w + label_w + SPACE_2 + ICON_SIZE + SPACE_2;
    let btn_id = Id::new(("rp_dd", id_salt));
    let popup_id = Id::new(("rp_dd_popup", id_salt));
    let (rect, resp) = ui.allocate_exact_size(vec2(width, CONTROL_H), Sense::click());
    let _ = btn_id;
    let open = ui.memory(|m| m.is_popup_open(popup_id));

    let bg = if open || resp.is_pointer_button_down_on() {
        pal.surface_active
    } else if resp.hovered() {
        pal.surface_hover
    } else {
        pal.surface
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(RADIUS_CONTROL as u8), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(RADIUS_CONTROL as u8),
        Stroke::new(
            1.0_f32,
            if open {
                pal.accent
            } else if resp.hovered() {
                pal.border_strong
            } else {
                pal.border
            },
        ),
        egui::StrokeKind::Inside,
    );
    paint_focus_ring(ui, rect, resp.has_focus(), pal);

    let mut x = rect.left() + SPACE_3;
    if let Some(ic) = leading {
        let ir = Rect::from_center_size(
            pos2(x + ICON_SIZE * 0.5, rect.center().y),
            vec2(ICON_SIZE, ICON_SIZE),
        );
        icons::paint(ui.painter(), ir, ic, pal.text_secondary);
        x += ICON_SIZE + SPACE_2;
    }
    ui.painter().text(
        pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        pal.text_primary,
    );
    let chev_r = Rect::from_center_size(
        pos2(rect.right() - SPACE_2 - ICON_SIZE * 0.5, rect.center().y),
        vec2(ICON_SIZE - 2.0, ICON_SIZE - 2.0),
    );
    icons::paint(ui.painter(), chev_r, Icon::ChevronDown, pal.text_secondary);

    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }

    let mut picked = None;
    egui::popup::popup_below_widget(
        ui,
        popup_id,
        &resp,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_min_width(width.max(156.0));
            for (idx, opt) in options.iter().enumerate() {
                let row_w = ui.available_width();
                let (row_r, row_resp) =
                    ui.allocate_exact_size(vec2(row_w, CONTROL_H), Sense::click());
                let is_sel = idx == selected;
                if row_resp.hovered() {
                    ui.painter()
                        .rect_filled(row_r, CornerRadius::same(6), pal.surface_hover);
                } else if is_sel {
                    ui.painter()
                        .rect_filled(row_r, CornerRadius::same(6), pal.accent_soft);
                }
                if is_sel {
                    let chk_r = Rect::from_center_size(
                        pos2(row_r.left() + SPACE_3 + 4.0, row_r.center().y),
                        vec2(14.0, 14.0),
                    );
                    icons::paint(ui.painter(), chk_r, Icon::Check, pal.accent);
                }
                ui.painter().text(
                    pos2(row_r.left() + 30.0, row_r.center().y),
                    Align2::LEFT_CENTER,
                    *opt,
                    if is_sel {
                        Palette::semibold(FONT_BODY)
                    } else {
                        Palette::regular(FONT_BODY)
                    },
                    pal.text_primary,
                );
                if row_resp.clicked() {
                    picked = Some(idx);
                    ui.memory_mut(|m| m.close_popup());
                }
            }
        },
    );

    picked
}

/// One rounded 32 px segmented control (`All` / `Photos` / `Videos`) with equal-padded segments.
pub fn segmented_control(
    ui: &mut Ui,
    pal: Palette,
    id_salt: &str,
    labels: &[&str],
    active_idx: usize,
) -> Option<usize> {
    let seg_w = 58.0_f32;
    let pad = 3.0_f32;
    let total_w = pad * 2.0 + seg_w * (labels.len() as f32);
    let (container, _) = ui.allocate_exact_size(vec2(total_w, CONTROL_H), Sense::hover());

    ui.painter().rect_filled(
        container,
        CornerRadius::same(RADIUS_CONTROL as u8),
        pal.surface,
    );
    ui.painter().rect_stroke(
        container,
        CornerRadius::same(RADIUS_CONTROL as u8),
        Stroke::new(1.0_f32, pal.border),
        egui::StrokeKind::Inside,
    );

    let mut chosen = None;
    for (idx, lbl) in labels.iter().enumerate() {
        let seg_rect = Rect::from_min_size(
            pos2(
                container.left() + pad + (idx as f32) * seg_w,
                container.top() + pad,
            ),
            vec2(seg_w, CONTROL_H - pad * 2.0),
        );
        let resp = ui.interact(seg_rect, Id::new(("rp_seg", id_salt, idx)), Sense::click());
        let is_active = idx == active_idx;
        let bg = if is_active {
            if resp.is_pointer_button_down_on() {
                pal.accent_pressed
            } else if resp.hovered() {
                pal.accent_hover
            } else {
                pal.accent
            }
        } else if resp.is_pointer_button_down_on() {
            pal.surface_active
        } else if resp.hovered() {
            pal.surface_hover
        } else {
            Color32::TRANSPARENT
        };
        let fg = if is_active {
            pal.accent_text
        } else if resp.hovered() {
            pal.text_primary
        } else {
            pal.text_secondary
        };

        ui.painter()
            .rect_filled(seg_rect, CornerRadius::same(6), bg);
        paint_focus_ring(ui, seg_rect, resp.has_focus(), pal);
        ui.painter().text(
            seg_rect.center(),
            Align2::CENTER_CENTER,
            *lbl,
            if is_active {
                Palette::semibold(FONT_BODY)
            } else {
                Palette::regular(FONT_BODY)
            },
            fg,
        );
        if resp.clicked() && !is_active {
            chosen = Some(idx);
        }
    }
    chosen
}

/// Reusable 32 px thumbnail size slider: small-grid icon left, 4 px track, accent fill,
/// 16 px shadowed thumb, large-grid icon right, drag tooltip, and zero "Size" text label.
pub fn size_slider(ui: &mut Ui, pal: Palette, value: &mut f32, min: f32, max: f32) -> bool {
    let total_w = 128.0_f32;
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, CONTROL_H), Sense::hover());

    let left_icon = Rect::from_center_size(
        pos2(rect.left() + ICON_SIZE * 0.5, rect.center().y),
        vec2(ICON_SIZE, ICON_SIZE),
    );
    let right_icon = Rect::from_center_size(
        pos2(rect.right() - ICON_SIZE * 0.5, rect.center().y),
        vec2(ICON_SIZE, ICON_SIZE),
    );
    icons::paint(ui.painter(), left_icon, Icon::GridSmall, pal.text_secondary);
    icons::paint(
        ui.painter(),
        right_icon,
        Icon::GridLarge,
        pal.text_secondary,
    );

    let track_l = left_icon.right() + SPACE_2 + 6.0;
    let track_r = right_icon.left() - SPACE_2 - 6.0;
    let track_w = (track_r - track_l).max(40.0);
    let hit_rect = Rect::from_min_max(
        pos2(track_l - 8.0, rect.top()),
        pos2(track_r + 8.0, rect.bottom()),
    );
    let resp = ui.interact(
        hit_rect,
        ui.id().with("rp_size_slider"),
        Sense::click_and_drag(),
    );

    let mut changed = false;
    if (resp.clicked() || resp.dragged()) && resp.interact_pointer_pos().is_some() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - track_l) / track_w).clamp(0.0, 1.0);
            let next = min + t * (max - min);
            if (next - *value).abs() > 0.2 {
                *value = next;
                changed = true;
            }
        }
    }

    let t = ((*value - min) / (max - min).max(1.0)).clamp(0.0, 1.0);
    let cy = rect.center().y;
    let track_h = SPACE_1;
    let full_track = Rect::from_min_max(
        pos2(track_l, cy - track_h * 0.5),
        pos2(track_r, cy + track_h * 0.5),
    );
    let thumb_x = track_l + t * track_w;
    let fill_track = Rect::from_min_max(
        pos2(track_l, cy - track_h * 0.5),
        pos2(thumb_x, cy + track_h * 0.5),
    );

    ui.painter()
        .rect_filled(full_track, CornerRadius::same(2), pal.surface_active);
    ui.painter()
        .rect_filled(fill_track, CornerRadius::same(2), pal.accent);

    // 16 px thumb with soft drop shadow
    let thumb_center = pos2(thumb_x, cy);
    ui.painter()
        .circle_filled(thumb_center + vec2(0.0, 1.5), 9.0, pal.thumb_shadow);
    let thumb_color = if resp.is_pointer_button_down_on() {
        pal.accent_pressed
    } else if resp.hovered() {
        pal.accent_hover
    } else {
        pal.accent
    };
    ui.painter().circle_filled(thumb_center, 8.0, thumb_color);
    ui.painter()
        .circle_stroke(thumb_center, 8.0, Stroke::new(1.5_f32, pal.surface));
    paint_focus_ring(
        ui,
        Rect::from_center_size(thumb_center, vec2(18.0, 18.0)),
        resp.has_focus(),
        pal,
    );

    if resp.dragged() {
        let tip = egui::Area::new(Id::new("rp_slider_tip"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos2(thumb_x - 24.0, rect.bottom() + 4.0));
        tip.show(ui.ctx(), |ui| {
            egui::Frame::NONE
                .fill(pal.surface)
                .stroke(Stroke::new(1.0_f32, pal.border_strong))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(format!("{:.0} px", *value))
                            .font(Palette::semibold(FONT_CAPTION))
                            .color(pal.text_primary),
                    );
                });
        });
    }

    changed
}

/// Crisp 18x18 Windows 11 Fluent checkbox with rounded corners, forest-green checked fill,
/// embedded SVG checkmark, and 2 px focus ring.
pub fn fluent_checkbox(ui: &mut Ui, pal: Palette, checked: &mut bool, label: &str) -> bool {
    let row_h = 28.0_f32;
    let font = Palette::regular(FONT_BODY);
    let label_w = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), pal.text_primary)
        .size()
        .x;
    let (rect, resp) = ui.allocate_exact_size(
        vec2(18.0 + SPACE_2 + label_w + SPACE_1, row_h),
        Sense::click(),
    );
    if resp.clicked() {
        *checked = !*checked;
    }

    let box_rect =
        Rect::from_center_size(pos2(rect.left() + 9.0, rect.center().y), vec2(18.0, 18.0));
    let bg = if *checked {
        if resp.hovered() {
            pal.accent_hover
        } else {
            pal.accent
        }
    } else if resp.hovered() {
        pal.surface_hover
    } else {
        pal.surface
    };
    ui.painter()
        .rect_filled(box_rect, CornerRadius::same(4), bg);
    ui.painter().rect_stroke(
        box_rect,
        CornerRadius::same(4),
        Stroke::new(
            1.0_f32,
            if *checked {
                pal.accent
            } else if resp.hovered() {
                pal.border_strong
            } else {
                pal.border
            },
        ),
        egui::StrokeKind::Inside,
    );
    if *checked {
        icons::paint(
            ui.painter(),
            box_rect.shrink(3.0),
            Icon::Check,
            pal.accent_text,
        );
    }
    paint_focus_ring(ui, box_rect, resp.has_focus(), pal);

    ui.painter().text(
        pos2(box_rect.right() + SPACE_2, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        pal.text_primary,
    );
    resp.clicked()
}
