//! Embedded Lucide-style 24x24 SVG vector icons rendered crisply at any DPI with zero extra crates.

use egui::{pos2, Color32, Painter, Rect, Shape, Stroke};

/// Semantic icon set used across the sidebar, toolbar, gallery tiles, viewer, and dialogs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Photos,
    Video,
    Star,
    Folder,
    Trash,
    Undo,
    Settings,
    Usb,
    Lock,
    Shield,
    Search,
    Download,
    Check,
    Close,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Calendar,
    ArrowUpDown,
    GridSmall,
    GridLarge,
    Play,
    Refresh,
    Warning,
    Phone,
    ImageOff,
}

/// Embedded Lucide-derived SVG source (`viewBox="0 0 24 24"`, stroke-only monochrome).
pub fn svg_source(icon: Icon) -> &'static str {
    match icon {
        Icon::Photos => {
            r#"<svg viewBox="0 0 24 24"><rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="9" cy="9" r="2"/><path d="M21 15 L16 10 L5 21"/></svg>"#
        }
        Icon::Video => {
            r#"<svg viewBox="0 0 24 24"><rect x="2" y="6" width="14" height="12" rx="2"/><path d="M22 8 L16 12 L22 16 Z"/></svg>"#
        }
        Icon::Star => {
            r#"<svg viewBox="0 0 24 24"><path d="M12 2 L15 9 L22 9 L16.5 14 L18.5 21 L12 17 L5.5 21 L7.5 14 L2 9 L9 9 Z"/></svg>"#
        }
        Icon::Folder => r#"<svg viewBox="0 0 24 24"><path d="M4 20 H20 V7 H12 L10 4 H4 Z"/></svg>"#,
        Icon::Trash => {
            r#"<svg viewBox="0 0 24 24"><path d="M3 6 H21"/><path d="M8 6 V4 H16 V6"/><path d="M19 6 L18 20 H6 L5 6"/><path d="M10 11 V16"/><path d="M14 11 V16"/></svg>"#
        }
        Icon::Undo => {
            r#"<svg viewBox="0 0 24 24"><path d="M3 7 V13 H9"/><path d="M3 13 C5 8 10 5 15 6 C19 7 21 11 21 15"/></svg>"#
        }
        Icon::Settings => {
            r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="3"/><circle cx="12" cy="12" r="7.5"/><path d="M12 2 V4.5"/><path d="M12 19.5 V22"/><path d="M2 12 H4.5"/><path d="M19.5 12 H22"/><path d="M4.9 4.9 L6.7 6.7"/><path d="M17.3 17.3 L19.1 19.1"/><path d="M19.1 4.9 L17.3 6.7"/><path d="M6.7 17.3 L4.9 19.1"/></svg>"#
        }
        Icon::Usb => {
            r#"<svg viewBox="0 0 24 24"><path d="M12 3 V19"/><path d="M10 5 L12 2.5 L14 5"/><circle cx="12" cy="20" r="1.5"/><path d="M12 14 L7 10 V7"/><circle cx="7" cy="6" r="1.3"/><path d="M12 12 L17 8.5 V6.5"/><rect x="15.8" y="4.5" width="2.4" height="2.4" rx="0.4"/></svg>"#
        }
        Icon::Lock => {
            r#"<svg viewBox="0 0 24 24"><rect x="4" y="11" width="16" height="10" rx="2"/><path d="M8 11 V7 C8 4.8 9.8 3 12 3 C14.2 3 16 4.8 16 7 V11"/></svg>"#
        }
        Icon::Shield => {
            r#"<svg viewBox="0 0 24 24"><path d="M12 2 L20 5.5 V11.5 C20 16.5 16.5 20.5 12 22 C7.5 20.5 4 16.5 4 11.5 V5.5 Z"/><path d="M9 12 L11.2 14.2 L15.5 9.8"/></svg>"#
        }
        Icon::Search => {
            r#"<svg viewBox="0 0 24 24"><circle cx="11" cy="11" r="7"/><path d="M21 21 L16.2 16.2"/></svg>"#
        }
        Icon::Download => {
            r#"<svg viewBox="0 0 24 24"><path d="M12 3 V15"/><path d="M7 10 L12 15 L17 10"/><path d="M4 17 V20 H20 V17"/></svg>"#
        }
        Icon::Check => r#"<svg viewBox="0 0 24 24"><path d="M4 12.5 L9.5 18 L20 6.5"/></svg>"#,
        Icon::Close => {
            r#"<svg viewBox="0 0 24 24"><path d="M6 6 L18 18"/><path d="M18 6 L6 18"/></svg>"#
        }
        Icon::ChevronDown => r#"<svg viewBox="0 0 24 24"><path d="M6 9 L12 15 L18 9"/></svg>"#,
        Icon::ChevronLeft => r#"<svg viewBox="0 0 24 24"><path d="M15 6 L9 12 L15 18"/></svg>"#,
        Icon::ChevronRight => r#"<svg viewBox="0 0 24 24"><path d="M9 6 L15 12 L9 18"/></svg>"#,
        Icon::Calendar => {
            r#"<svg viewBox="0 0 24 24"><rect x="3" y="5" width="18" height="16" rx="2"/><path d="M8 3 V7"/><path d="M16 3 V7"/><path d="M3 10 H21"/></svg>"#
        }
        Icon::ArrowUpDown => {
            r#"<svg viewBox="0 0 24 24"><path d="M8 4 V20"/><path d="M4.5 7.5 L8 4 L11.5 7.5"/><path d="M16 20 V4"/><path d="M12.5 16.5 L16 20 L19.5 16.5"/></svg>"#
        }
        Icon::GridSmall => {
            r#"<svg viewBox="0 0 24 24"><rect x="3" y="3" width="5" height="5" rx="1"/><rect x="10" y="3" width="5" height="5" rx="1"/><rect x="17" y="3" width="4" height="5" rx="1"/><rect x="3" y="10" width="5" height="5" rx="1"/><rect x="10" y="10" width="5" height="5" rx="1"/><rect x="17" y="10" width="4" height="5" rx="1"/><rect x="3" y="17" width="5" height="4" rx="1"/><rect x="10" y="17" width="5" height="4" rx="1"/><rect x="17" y="17" width="4" height="4" rx="1"/></svg>"#
        }
        Icon::GridLarge => {
            r#"<svg viewBox="0 0 24 24"><rect x="3" y="3" width="8" height="8" rx="1.5"/><rect x="13" y="3" width="8" height="8" rx="1.5"/><rect x="3" y="13" width="8" height="8" rx="1.5"/><rect x="13" y="13" width="8" height="8" rx="1.5"/></svg>"#
        }
        Icon::Play => r#"<svg viewBox="0 0 24 24"><path d="M7 5 L19 12 L7 19 Z" fill="1"/></svg>"#,
        Icon::Refresh => {
            r#"<svg viewBox="0 0 24 24"><path d="M20 11 C19.5 6.8 16 3.5 11.8 3.5 C8.5 3.5 5.6 5.5 4.3 8.4"/><path d="M4 4 V8.6 H8.6"/><path d="M4 13 C4.5 17.2 8 20.5 12.2 20.5 C15.5 20.5 18.4 18.5 19.7 15.6"/><path d="M20 20 V15.4 H15.4"/></svg>"#
        }
        Icon::Warning => {
            r#"<svg viewBox="0 0 24 24"><path d="M12 3 L22 20 H2 Z"/><path d="M12 9 V14"/><circle cx="12" cy="17.2" r="0.8" fill="1"/></svg>"#
        }
        Icon::Phone => {
            r#"<svg viewBox="0 0 24 24"><rect x="6" y="2.5" width="12" height="19" rx="2"/><path d="M10.5 18.5 H13.5"/></svg>"#
        }
        Icon::ImageOff => {
            r#"<svg viewBox="0 0 24 24"><rect x="3" y="3" width="18" height="18" rx="2"/><path d="M3 21 L21 3"/><path d="M21 15 L16 10 L12 14"/></svg>"#
        }
    }
}

/// Paint an embedded SVG icon scaled crisply into `rect` with stroke width tuned for 16 px UI clarity.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let size = rect.width().min(rect.height());
    let origin = pos2(rect.center().x - size * 0.5, rect.center().y - size * 0.5);
    let scale = size / 24.0;
    let stroke = Stroke::new((1.75 * scale).clamp(1.15, 2.2), color);
    let map = |x: f32, y: f32| pos2(origin.x + x * scale, origin.y + y * scale);

    let svg = svg_source(icon);
    let mut rest = svg;
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('>') else {
            break;
        };
        let tag = after[..close].trim();
        rest = &after[close + 1..];

        if let Some(body) = tag.strip_prefix("rect ") {
            let x = attr_f32(body, "x").unwrap_or(0.0);
            let y = attr_f32(body, "y").unwrap_or(0.0);
            let w = attr_f32(body, "width").unwrap_or(0.0);
            let h = attr_f32(body, "height").unwrap_or(0.0);
            let rx = attr_f32(body, "rx").unwrap_or(0.0) * scale;
            let r = Rect::from_min_max(map(x, y), map(x + w, y + h));
            painter.rect_stroke(r, rx, stroke, egui::StrokeKind::Middle);
        } else if let Some(body) = tag.strip_prefix("circle ") {
            let cx = attr_f32(body, "cx").unwrap_or(0.0);
            let cy = attr_f32(body, "cy").unwrap_or(0.0);
            let rad = attr_f32(body, "r").unwrap_or(0.0) * scale;
            if body.contains("fill=\"1\"") {
                painter.circle_filled(map(cx, cy), rad.max(1.0), color);
            } else {
                painter.circle_stroke(map(cx, cy), rad, stroke);
            }
        } else if let Some(body) = tag.strip_prefix("path ") {
            if let Some(d) = attr_str(body, "d") {
                let filled = body.contains("fill=\"1\"");
                render_path(painter, d, map, stroke, color, filled);
            }
        }
    }
}

fn attr_str<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=\"");
    let idx = tag.find(&needle)?;
    let start = idx + needle.len();
    let end = tag[start..].find('"')? + start;
    Some(&tag[start..end])
}

fn attr_f32(tag: &str, name: &str) -> Option<f32> {
    attr_str(tag, name)?.parse::<f32>().ok()
}

/// Tokenize SVG path `d` separating single command letters (`M`, `L`, `H`, `V`, `C`, `Z`)
/// even when immediately followed by a number (e.g. `M21`, `L16`, `H20`, `V7`).
fn tokenize_svg_path(d: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut buf = String::new();
    for ch in d.chars() {
        if matches!(ch, 'M' | 'L' | 'H' | 'V' | 'C' | 'Z') {
            if !buf.is_empty() {
                tokens.push(std::mem::take(&mut buf));
            }
            tokens.push(ch.to_string());
        } else if ch.is_whitespace() || ch == ',' {
            if !buf.is_empty() {
                tokens.push(std::mem::take(&mut buf));
            }
        } else {
            buf.push(ch);
        }
    }
    if !buf.is_empty() {
        tokens.push(buf);
    }
    tokens
}

fn render_path(
    painter: &Painter,
    d: &str,
    map: impl Fn(f32, f32) -> egui::Pos2,
    stroke: Stroke,
    color: Color32,
    filled: bool,
) {
    let tokens = tokenize_svg_path(d);
    let mut i = 0usize;
    let mut cur = (0.0f32, 0.0f32);
    let mut pts = Vec::new();
    let mut closed = false;

    while i < tokens.len() {
        match tokens[i].as_str() {
            "M" if i + 2 < tokens.len() => {
                if !pts.is_empty() {
                    flush_subpath(painter, &pts, closed, filled, stroke, color);
                    pts.clear();
                    closed = false;
                }
                if let (Ok(x), Ok(y)) = (tokens[i + 1].parse(), tokens[i + 2].parse()) {
                    cur = (x, y);
                    pts.push(map(x, y));
                }
                i += 3;
            }
            "L" if i + 2 < tokens.len() => {
                if let (Ok(x), Ok(y)) = (tokens[i + 1].parse(), tokens[i + 2].parse()) {
                    cur = (x, y);
                    pts.push(map(x, y));
                }
                i += 3;
            }
            "H" if i + 1 < tokens.len() => {
                if let Ok(x) = tokens[i + 1].parse() {
                    cur.0 = x;
                    pts.push(map(cur.0, cur.1));
                }
                i += 2;
            }
            "V" if i + 1 < tokens.len() => {
                if let Ok(y) = tokens[i + 1].parse() {
                    cur.1 = y;
                    pts.push(map(cur.0, cur.1));
                }
                i += 2;
            }
            "C" if i + 6 < tokens.len() => {
                if let (Ok(x1), Ok(y1), Ok(x2), Ok(y2), Ok(x3), Ok(y3)) = (
                    tokens[i + 1].parse::<f32>(),
                    tokens[i + 2].parse::<f32>(),
                    tokens[i + 3].parse::<f32>(),
                    tokens[i + 4].parse::<f32>(),
                    tokens[i + 5].parse::<f32>(),
                    tokens[i + 6].parse::<f32>(),
                ) {
                    let (x0, y0) = cur;
                    for step in 1..=8 {
                        let t = step as f32 / 8.0;
                        let mt = 1.0 - t;
                        let x = mt * mt * mt * x0
                            + 3.0 * mt * mt * t * x1
                            + 3.0 * mt * t * t * x2
                            + t * t * t * x3;
                        let y = mt * mt * mt * y0
                            + 3.0 * mt * mt * t * y1
                            + 3.0 * mt * t * t * y2
                            + t * t * t * y3;
                        pts.push(map(x, y));
                    }
                    cur = (x3, y3);
                }
                i += 7;
            }
            "Z" => {
                closed = true;
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }

    if !pts.is_empty() {
        flush_subpath(painter, &pts, closed, filled, stroke, color);
    }
}

fn flush_subpath(
    painter: &Painter,
    pts: &[egui::Pos2],
    closed: bool,
    filled: bool,
    stroke: Stroke,
    color: Color32,
) {
    if filled && pts.len() >= 3 {
        painter.add(Shape::convex_polygon(pts.to_vec(), color, Stroke::NONE));
    } else if closed {
        painter.add(Shape::closed_line(pts.to_vec(), stroke));
    } else {
        painter.add(Shape::line(pts.to_vec(), stroke));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_compact_svg_commands() {
        let toks = tokenize_svg_path("M21 15 L16 10 L5 21 Z");
        assert_eq!(
            toks,
            vec!["M", "21", "15", "L", "16", "10", "L", "5", "21", "Z"]
        );
        let folder = tokenize_svg_path("M4 20 H20 V7 H12 L10 4 H4 Z");
        assert_eq!(folder[0], "M");
        assert_eq!(folder[3], "H");
        assert_eq!(folder[5], "V");
    }
}
