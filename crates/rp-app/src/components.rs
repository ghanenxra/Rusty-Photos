//! Borderless, tone-layered Fluent controls with 140 ms ease-out transitions.
//!
//! No resting borders: elevation comes from a single tonal step above the parent surface.
//! Only keyboard focus reveals a 1 px hairline (8% opacity) plus the 2 px accent focus ring.

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Id, Rect, Response, Sense, Stroke, Ui};

use crate::icons::{self, Icon};
use crate::theme::{
    Palette, CONTROL_H, FOCUS_RING_W, FONT_BODY, FONT_CAPTION, ICON_SIZE, RADIUS_CHECK,
    RADIUS_CONTROL, SPACE_1, SPACE_2, SPACE_3, TRANSITION_SECS,
};

/// Visual intent for reusable buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    /// Neutral raised surface fill (primary affirmative in calm Fluent surfaces).
    Primary,
    /// Soft tonal secondary fill.
    Secondary,
    /// Soft muted red tint background (no outline, no loud solid red block).
    Destructive,
}

fn ease_out(ui: &Ui, id: Id, target: bool) -> f32 {
    let raw = ui.ctx().animate_bool_with_time(id, target, TRANSITION_SECS);
    // Cubic ease-out curve for crisp, calm 140 ms feel.
    1.0 - (1.0 - raw).powi(3)
}

fn paint_focus_only(ui: &Ui, rect: Rect, radius: f32, focused: bool, pal: Palette) {
    if focused {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(radius as u8),
            Stroke::new(1.0_f32, pal.focus_hairline),
            egui::StrokeKind::Inside,
        );
        ui.painter().rect_stroke(
            rect.expand(1.5),
            CornerRadius::same((radius + 1.5) as u8),
            Stroke::new(FOCUS_RING_W, pal.accent),
            egui::StrokeKind::Outside,
        );
    }
}

/// Borderless 32x32 rounded icon button with animated hover/press and focus-only ring.
pub fn icon_button(
    ui: &mut Ui,
    pal: Palette,
    id_salt: impl std::hash::Hash,
    icon: Icon,
    tooltip: &str,
    enabled: bool,
) -> Response {
    let id = ui.id().with(id_salt);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(CONTROL_H, CONTROL_H), sense);
    let hov = ease_out(ui, id.with("h"), enabled && resp.hovered());
    let prs = ease_out(
        ui,
        id.with("p"),
        enabled && resp.is_pointer_button_down_on(),
    );

    let mut bg = Palette::lerp_color(pal.control_fill, pal.hover, hov);
    bg = Palette::lerp_color(bg, pal.selected, prs);
    let fg = if !enabled {
        pal.text_caption
    } else {
        Palette::lerp_color(pal.text_secondary, pal.text_primary, hov.max(prs))
    };

    ui.painter()
        .rect_filled(rect, CornerRadius::same(RADIUS_CONTROL as u8), bg);
    paint_focus_only(ui, rect, RADIUS_CONTROL, resp.has_focus(), pal);
    let icon_rect = Rect::from_center_size(rect.center(), vec2(ICON_SIZE, ICON_SIZE));
    icons::paint(ui.painter(), icon_rect, icon, fg);
    if !tooltip.is_empty() {
        resp.on_hover_text(tooltip)
    } else {
        resp
    }
}

/// Borderless 32 px tone-filled action button (`Primary`, `Secondary`, or muted `Destructive` tint).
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
    let id = resp.id;
    let hov = ease_out(ui, id.with("h"), enabled && resp.hovered());
    let prs = ease_out(
        ui,
        id.with("p"),
        enabled && resp.is_pointer_button_down_on(),
    );

    let (bg, fg) = match (variant, enabled) {
        (ButtonVariant::Destructive, true) => (
            Palette::lerp_color(pal.destructive_bg, pal.destructive_bg_hover, hov.max(prs)),
            pal.destructive_text,
        ),
        (ButtonVariant::Primary, true) => {
            let base = Palette::lerp_color(pal.selected, pal.hover, hov * 0.4);
            (
                Palette::lerp_color(base, pal.selected, prs),
                pal.text_primary,
            )
        }
        (ButtonVariant::Secondary, true) => {
            let base = Palette::lerp_color(pal.control_fill, pal.hover, hov);
            (
                Palette::lerp_color(base, pal.selected, prs),
                pal.text_primary,
            )
        }
        (_, false) => (pal.control_fill, pal.text_caption),
    };

    ui.painter()
        .rect_filled(rect, CornerRadius::same(RADIUS_CONTROL as u8), bg);
    paint_focus_only(ui, rect, RADIUS_CONTROL, resp.has_focus(), pal);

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

/// Borderless 32 px search box with left magnifier icon, placeholder, clear (X) button,
/// animated hover tone, and focus-only ring.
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
    let focused = ui.memory(|m| m.has_focus(edit_id));
    let hovered = ui.rect_contains_pointer(rect);
    let hov = ease_out(ui, edit_id.with("h"), hovered || focused);
    let has_text = !text.is_empty();
    let clear_w = if has_text { 28.0 } else { SPACE_2 };

    let bg = Palette::lerp_color(pal.control_fill, pal.hover, hov);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(RADIUS_CONTROL as u8), bg);

    let icon_rect = Rect::from_center_size(
        pos2(rect.left() + SPACE_3 + 6.0, rect.center().y),
        vec2(ICON_SIZE, ICON_SIZE),
    );
    icons::paint(
        ui.painter(),
        icon_rect,
        Icon::Search,
        if focused {
            pal.text_primary
        } else {
            pal.text_secondary
        },
    );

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
                    .hint_text(egui::RichText::new(placeholder).color(pal.text_caption))
                    .desired_width(input_rect.width()),
            );
            changed = r.changed();
            r
        })
        .inner
    });
    paint_focus_only(ui, rect, RADIUS_CONTROL, edit_resp.inner.has_focus(), pal);

    if has_text {
        let clr_rect =
            Rect::from_center_size(pos2(rect.right() - 15.0, rect.center().y), vec2(20.0, 20.0));
        let clr_resp = ui.interact(clr_rect, ui.id().with("rp_search_clear"), Sense::click());
        if clr_resp.hovered() {
            ui.painter()
                .rect_filled(clr_rect, CornerRadius::same(6), pal.selected);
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

/// Exact rendered width of `dropdown_button` so toolbars can budget remaining space with zero overlap.
pub fn dropdown_width(ui: &Ui, label: &str, has_leading: bool) -> f32 {
    let font = Palette::regular(FONT_BODY);
    let label_w = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::WHITE)
        .size()
        .x;
    let lead_w = if has_leading {
        ICON_SIZE + SPACE_2
    } else {
        0.0
    };
    SPACE_3 + lead_w + label_w + SPACE_2 + ICON_SIZE + SPACE_2
}

/// Borderless 32 px dropdown button with optional leading icon, chevron-down, and soft elevated menu.
/// Supports `force_open` purely for deterministic screenshot verification.
pub fn dropdown_button(
    ui: &mut Ui,
    pal: Palette,
    id_salt: &str,
    leading: Option<Icon>,
    options: &[&str],
    selected: usize,
    force_open: bool,
) -> Option<usize> {
    let label = options.get(selected).copied().unwrap_or("");
    let font = Palette::regular(FONT_BODY);
    let width = dropdown_width(ui, label, leading.is_some());
    let popup_id = Id::new(("rp_dd_popup", id_salt));
    let (rect, resp) = ui.allocate_exact_size(vec2(width, CONTROL_H), Sense::click());
    if force_open && !ui.memory(|m| m.is_popup_open(popup_id)) {
        ui.memory_mut(|m| m.open_popup(popup_id));
    }
    let open = ui.memory(|m| m.is_popup_open(popup_id));
    let hov = ease_out(ui, popup_id.with("h"), resp.hovered() || open);
    let prs = ease_out(ui, popup_id.with("p"), resp.is_pointer_button_down_on());

    let mut bg = Palette::lerp_color(pal.control_fill, pal.hover, hov);
    bg = Palette::lerp_color(bg, pal.selected, prs.max(if open { 1.0 } else { 0.0 }));

    ui.painter()
        .rect_filled(rect, CornerRadius::same(RADIUS_CONTROL as u8), bg);
    paint_focus_only(ui, rect, RADIUS_CONTROL, resp.has_focus(), pal);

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
            ui.set_min_width(width.max(164.0));
            ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
            for (idx, opt) in options.iter().enumerate() {
                let row_w = ui.available_width();
                let (row_r, row_resp) =
                    ui.allocate_exact_size(vec2(row_w, CONTROL_H), Sense::click());
                let is_sel = idx == selected;
                let rhov = ease_out(ui, popup_id.with(("row", idx)), row_resp.hovered());
                let row_bg = if is_sel {
                    Palette::lerp_color(pal.selected, pal.hover, rhov * 0.3)
                } else {
                    Palette::lerp_color(Color32::TRANSPARENT, pal.hover, rhov)
                };
                ui.painter().rect_filled(
                    row_r,
                    CornerRadius::same((RADIUS_CONTROL - 2.0) as u8),
                    row_bg,
                );
                if is_sel {
                    let chk_r = Rect::from_center_size(
                        pos2(row_r.left() + SPACE_3 + 3.0, row_r.center().y),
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

/// Borderless 32 px segmented control (`All` / `Photos` / `Videos`) using neutral raised tone
/// (`selected`) for the active segment instead of saturated green.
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
        pal.control_fill,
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
        let seg_id = Id::new(("rp_seg", id_salt, idx));
        let resp = ui.interact(seg_rect, seg_id, Sense::click());
        let is_active = idx == active_idx;
        let act = ease_out(ui, seg_id.with("a"), is_active);
        let hov = ease_out(ui, seg_id.with("h"), resp.hovered() && !is_active);

        let bg = Palette::lerp_color(
            Palette::lerp_color(Color32::TRANSPARENT, pal.hover, hov),
            pal.selected,
            act,
        );
        let fg = Palette::lerp_color(pal.text_secondary, pal.text_primary, act.max(hov));

        ui.painter().rect_filled(
            seg_rect,
            CornerRadius::same((RADIUS_CONTROL - 3.0) as u8),
            bg,
        );
        paint_focus_only(ui, seg_rect, RADIUS_CONTROL - 3.0, resp.has_focus(), pal);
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

/// Borderless 32 px thumbnail size slider: small-grid icon left, 4 px track, muted accent fill,
/// 16 px shadowed thumb, large-grid icon right, drag tooltip, zero text label.
pub fn size_slider(ui: &mut Ui, pal: Palette, value: &mut f32, min: f32, max: f32) -> bool {
    let total_w = 132.0_f32;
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
    if resp.clicked() || resp.dragged() {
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
        .rect_filled(full_track, CornerRadius::same(2), pal.selected);
    ui.painter()
        .rect_filled(fill_track, CornerRadius::same(2), pal.accent);

    let hov = ease_out(ui, resp.id.with("h"), resp.hovered() || resp.dragged());
    let thumb_center = pos2(thumb_x, cy);
    ui.painter()
        .circle_filled(thumb_center + vec2(0.0, 1.5), 9.0, pal.card_shadow);
    let thumb_color = Palette::lerp_color(pal.accent, pal.accent_hover, hov);
    ui.painter().circle_filled(thumb_center, 8.0, thumb_color);
    paint_focus_only(
        ui,
        Rect::from_center_size(thumb_center, vec2(18.0, 18.0)),
        9.0,
        resp.has_focus(),
        pal,
    );

    if resp.dragged() {
        let tip = egui::Area::new(Id::new("rp_slider_tip"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos2(thumb_x - 24.0, rect.bottom() + 4.0));
        tip.show(ui.ctx(), |ui| {
            egui::Frame::NONE
                .fill(pal.card)
                .shadow(pal.card_elevation())
                .corner_radius(CornerRadius::same(8))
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

/// 16 px checkbox with 5 px radius: unchecked = soft tone fill (no border),
/// checked = muted accent fill with thin check mark.
pub fn fluent_checkbox(ui: &mut Ui, pal: Palette, checked: &mut bool, label: &str) -> bool {
    let row_h = 28.0_f32;
    let font = Palette::regular(FONT_BODY);
    let label_w = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), pal.text_primary)
        .size()
        .x;
    let (rect, resp) = ui.allocate_exact_size(
        vec2(16.0 + SPACE_2 + label_w + SPACE_1, row_h),
        Sense::click(),
    );
    if resp.clicked() {
        *checked = !*checked;
    }

    let chk_anim = ease_out(ui, resp.id.with("chk"), *checked);
    let hov_anim = ease_out(ui, resp.id.with("hov"), resp.hovered());
    let box_rect =
        Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), vec2(16.0, 16.0));
    let unchecked_bg = Palette::lerp_color(pal.control_fill, pal.hover, hov_anim);
    let checked_bg = Palette::lerp_color(pal.accent, pal.accent_hover, hov_anim);
    let bg = Palette::lerp_color(unchecked_bg, checked_bg, chk_anim);

    ui.painter()
        .rect_filled(box_rect, CornerRadius::same(RADIUS_CHECK as u8), bg);
    if *checked {
        icons::paint(
            ui.painter(),
            box_rect.shrink(3.0),
            Icon::Check,
            pal.accent_check,
        );
    }
    paint_focus_only(ui, box_rect, RADIUS_CHECK, resp.has_focus(), pal);

    ui.painter().text(
        pos2(box_rect.right() + SPACE_2, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        pal.text_primary,
    );
    resp.clicked()
}
