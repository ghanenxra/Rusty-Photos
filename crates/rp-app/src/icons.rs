//! Minimal monochrome stroke icons painted directly via `egui::Painter` (zero emoji).

use egui::{pos2, Color32, Painter, Rect, Shape, Stroke};

/// Semantic icon set used in navigation, badges, viewer controls, and empty states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Photos,
    Video,
    Star,
    Folder,
    Settings,
    Usb,
    Lock,
    Shield,
    Search,
    Download,
    Check,
    Close,
    ChevronLeft,
    ChevronRight,
    Play,
    Refresh,
    Warning,
}

/// Paint `icon` centered within `rect` using `color`.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.42;
    let stroke = Stroke::new((s * 0.22).clamp(1.2, 2.0), color);

    match icon {
        Icon::Photos => {
            let box_rect = Rect::from_center_size(c, egui::vec2(s * 2.0, s * 1.6));
            painter.rect_stroke(box_rect, 2.0, stroke, egui::StrokeKind::Middle);
            painter.circle_filled(pos2(c.x - s * 0.42, c.y - s * 0.28), s * 0.17, color);
            let pts = vec![
                pos2(box_rect.left() + s * 0.2, box_rect.bottom() - s * 0.22),
                pos2(c.x - s * 0.15, c.y + s * 0.12),
                pos2(c.x + s * 0.18, c.y + s * 0.35),
                pos2(c.x + s * 0.48, c.y - s * 0.05),
                pos2(box_rect.right() - s * 0.18, box_rect.bottom() - s * 0.22),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        Icon::Video => {
            let body =
                Rect::from_center_size(pos2(c.x - s * 0.2, c.y), egui::vec2(s * 1.4, s * 1.25));
            painter.rect_stroke(body, 2.0, stroke, egui::StrokeKind::Middle);
            let lens = vec![
                pos2(body.right(), c.y - s * 0.22),
                pos2(c.x + s * 0.95, c.y - s * 0.5),
                pos2(c.x + s * 0.95, c.y + s * 0.5),
                pos2(body.right(), c.y + s * 0.22),
            ];
            painter.add(Shape::line(lens, stroke));
        }
        Icon::Star => {
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
                let r = if i % 2 == 0 { s * 1.0 } else { s * 0.44 };
                pts.push(pos2(c.x + angle.cos() * r, c.y + angle.sin() * r));
            }
            painter.add(Shape::closed_line(pts, stroke));
        }
        Icon::Folder => {
            let l = c.x - s * 0.95;
            let r = c.x + s * 0.95;
            let t = c.y - s * 0.65;
            let b = c.y + s * 0.72;
            let pts = vec![
                pos2(l, b),
                pos2(l, t),
                pos2(c.x - s * 0.2, t),
                pos2(c.x, t + s * 0.26),
                pos2(r, t + s * 0.26),
                pos2(r, b),
            ];
            painter.add(Shape::closed_line(pts, stroke));
        }
        Icon::Settings => {
            painter.circle_stroke(c, s * 0.4, stroke);
            painter.circle_stroke(c, s * 0.82, stroke);
            for i in 0..6 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_3;
                let p0 = pos2(c.x + a.cos() * s * 0.78, c.y + a.sin() * s * 0.78);
                let p1 = pos2(c.x + a.cos() * s * 1.02, c.y + a.sin() * s * 1.02);
                painter.line_segment([p0, p1], stroke);
            }
        }
        Icon::Usb => {
            painter.line_segment(
                [pos2(c.x, c.y - s * 0.95), pos2(c.x, c.y + s * 0.85)],
                stroke,
            );
            painter.circle_filled(pos2(c.x, c.y + s * 0.85), s * 0.22, color);
            painter.line_segment(
                [
                    pos2(c.x, c.y + s * 0.1),
                    pos2(c.x - s * 0.55, c.y - s * 0.35),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(c.x, c.y - s * 0.15),
                    pos2(c.x + s * 0.55, c.y - s * 0.55),
                ],
                stroke,
            );
            painter.circle_filled(pos2(c.x - s * 0.55, c.y - s * 0.35), s * 0.16, color);
            painter.circle_filled(pos2(c.x + s * 0.55, c.y - s * 0.55), s * 0.16, color);
            let arrow = vec![
                pos2(c.x - s * 0.24, c.y - s * 0.72),
                pos2(c.x, c.y - s * 1.0),
                pos2(c.x + s * 0.24, c.y - s * 0.72),
            ];
            painter.add(Shape::line(arrow, stroke));
        }
        Icon::Lock => {
            let body =
                Rect::from_center_size(pos2(c.x, c.y + s * 0.26), egui::vec2(s * 1.4, s * 1.05));
            painter.rect_stroke(body, 2.0, stroke, egui::StrokeKind::Middle);
            let arch = vec![
                pos2(c.x - s * 0.42, body.top()),
                pos2(c.x - s * 0.42, c.y - s * 0.62),
                pos2(c.x, c.y - s * 0.9),
                pos2(c.x + s * 0.42, c.y - s * 0.62),
                pos2(c.x + s * 0.42, body.top()),
            ];
            painter.add(Shape::line(arch, stroke));
        }
        Icon::Shield => {
            let pts = vec![
                pos2(c.x, c.y - s * 0.95),
                pos2(c.x + s * 0.82, c.y - s * 0.62),
                pos2(c.x + s * 0.7, c.y + s * 0.2),
                pos2(c.x, c.y + s * 0.95),
                pos2(c.x - s * 0.7, c.y + s * 0.2),
                pos2(c.x - s * 0.82, c.y - s * 0.62),
            ];
            painter.add(Shape::closed_line(pts, stroke));
            let check = vec![
                pos2(c.x - s * 0.34, c.y + s * 0.02),
                pos2(c.x - s * 0.06, c.y + s * 0.3),
                pos2(c.x + s * 0.4, c.y - s * 0.26),
            ];
            painter.add(Shape::line(check, stroke));
        }
        Icon::Search => {
            painter.circle_stroke(pos2(c.x - s * 0.18, c.y - s * 0.18), s * 0.58, stroke);
            painter.line_segment(
                [
                    pos2(c.x + s * 0.24, c.y + s * 0.24),
                    pos2(c.x + s * 0.85, c.y + s * 0.85),
                ],
                stroke,
            );
        }
        Icon::Download => {
            painter.line_segment(
                [pos2(c.x, c.y - s * 0.85), pos2(c.x, c.y + s * 0.35)],
                stroke,
            );
            let arrow = vec![
                pos2(c.x - s * 0.42, c.y - s * 0.05),
                pos2(c.x, c.y + s * 0.38),
                pos2(c.x + s * 0.42, c.y - s * 0.05),
            ];
            painter.add(Shape::line(arrow, stroke));
            let tray = vec![
                pos2(c.x - s * 0.82, c.y + s * 0.45),
                pos2(c.x - s * 0.82, c.y + s * 0.82),
                pos2(c.x + s * 0.82, c.y + s * 0.82),
                pos2(c.x + s * 0.82, c.y + s * 0.45),
            ];
            painter.add(Shape::line(tray, stroke));
        }
        Icon::Check => {
            let pts = vec![
                pos2(c.x - s * 0.72, c.y + s * 0.05),
                pos2(c.x - s * 0.18, c.y + s * 0.6),
                pos2(c.x + s * 0.8, c.y - s * 0.55),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        Icon::Close => {
            painter.line_segment(
                [
                    pos2(c.x - s * 0.65, c.y - s * 0.65),
                    pos2(c.x + s * 0.65, c.y + s * 0.65),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(c.x + s * 0.65, c.y - s * 0.65),
                    pos2(c.x - s * 0.65, c.y + s * 0.65),
                ],
                stroke,
            );
        }
        Icon::ChevronLeft => {
            let pts = vec![
                pos2(c.x + s * 0.35, c.y - s * 0.72),
                pos2(c.x - s * 0.42, c.y),
                pos2(c.x + s * 0.35, c.y + s * 0.72),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        Icon::ChevronRight => {
            let pts = vec![
                pos2(c.x - s * 0.35, c.y - s * 0.72),
                pos2(c.x + s * 0.42, c.y),
                pos2(c.x - s * 0.35, c.y + s * 0.72),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        Icon::Play => {
            let pts = vec![
                pos2(c.x - s * 0.48, c.y - s * 0.72),
                pos2(c.x + s * 0.72, c.y),
                pos2(c.x - s * 0.48, c.y + s * 0.72),
            ];
            painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Refresh => {
            painter.circle_stroke(c, s * 0.7, stroke);
            let tip = vec![
                pos2(c.x + s * 0.35, c.y - s * 0.85),
                pos2(c.x + s * 0.72, c.y - s * 0.45),
                pos2(c.x + s * 0.28, c.y - s * 0.35),
            ];
            painter.add(Shape::line(tip, stroke));
        }
        Icon::Warning => {
            let tri = vec![
                pos2(c.x, c.y - s * 0.88),
                pos2(c.x + s * 0.92, c.y + s * 0.78),
                pos2(c.x - s * 0.92, c.y + s * 0.78),
            ];
            painter.add(Shape::closed_line(tri, stroke));
            painter.line_segment(
                [pos2(c.x, c.y - s * 0.28), pos2(c.x, c.y + s * 0.22)],
                stroke,
            );
            painter.circle_filled(pos2(c.x, c.y + s * 0.48), s * 0.12, color);
        }
    }
}
