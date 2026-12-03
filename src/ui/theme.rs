//! Chzzk-like dark theme: colors, fonts, small drawing helpers (no emoji glyphs).
use eframe::egui::{self, epaint, Color32, FontFamily, FontId, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(0x14, 0x15, 0x17);
pub const PANEL: Color32 = Color32::from_rgb(0x1b, 0x1c, 0x1f);
pub const FIELD: Color32 = Color32::from_rgb(0x25, 0x26, 0x2a);
pub const HOVER: Color32 = Color32::from_rgb(0x2f, 0x30, 0x35);
pub const LINE: Color32 = Color32::from_rgb(0x2a, 0x2b, 0x2f);
pub const TEXT: Color32 = Color32::from_rgb(0xf2, 0xf3, 0xf5);
pub const SUB: Color32 = Color32::from_rgb(0xa3, 0xa5, 0xab);
pub const DIM: Color32 = Color32::from_rgb(0x70, 0x73, 0x7a);
pub const GREEN: Color32 = Color32::from_rgb(0x00, 0xff, 0xa3);
pub const RED: Color32 = Color32::from_rgb(0xff, 0x3b, 0x3b);
pub const GOLD: Color32 = Color32::from_rgb(0xff, 0xc8, 0x3d);

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn norm(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let reg = std::fs::read("C:\\Windows\\Fonts\\malgun.ttf").ok();
    let bd = std::fs::read("C:\\Windows\\Fonts\\malgunbd.ttf").ok();
    if let Some(b) = &reg {
        fonts.font_data.insert("malgun".into(), Arc::new(egui::FontData::from_owned(b.clone())));
        for fam in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(fam).or_default().insert(0, "malgun".into());
        }
    }
    // Fallback fonts for symbols that Malgun lacks (checked after Malgun).
    for (name, path) in [("segoeui", "C:/Windows/Fonts/segoeui.ttf"), ("seguisym", "C:/Windows/Fonts/seguisym.ttf")] {
        if let Ok(b) = std::fs::read(path) {
            fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(b)));
            for fam in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts.families.entry(fam).or_default().push(name.into());
            }
        }
    }
    let bold_name = if bd.is_some() { "malgunbd" } else { "malgun" };
    if let Some(b) = bd {
        fonts.font_data.insert("malgunbd".into(), Arc::new(egui::FontData::from_owned(b)));
    }
    let mut list: Vec<String> = vec![bold_name.to_string()];
    list.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    fonts.families.insert(FontFamily::Name("bold".into()), list);
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = PANEL;
    v.override_text_color = None;
    v.window_stroke = Stroke::new(1.0, LINE);
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(0, 255, 163, 70);
    v.selection.stroke = Stroke::new(1.0, GREEN);
    v.hyperlink_color = GREEN;
    let r = egui::CornerRadius::same(8);
    v.window_corner_radius = egui::CornerRadius::same(12);
    v.menu_corner_radius = egui::CornerRadius::same(10);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = r;
    }
    v.widgets.noninteractive.bg_fill = PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.bg_fill = FIELD;
    v.widgets.inactive.weak_bg_fill = FIELD;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.bg_fill = HOVER;
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.active.bg_fill = HOVER;
    v.widgets.active.weak_bg_fill = HOVER;
    v.widgets.active.fg_stroke = Stroke::new(1.0, GREEN);
    v.widgets.open.bg_fill = FIELD;
    v.widgets.open.weak_bg_fill = FIELD;
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
    });
}

pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Single-line text, cut with an ellipsis at `width`. Returns the painted rect.
pub fn fit_text(ui: &Ui, pos: Pos2, text: &str, font: FontId, color: Color32, width: f32) -> Rect {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, width.max(1.0));
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let r = Rect::from_min_size(pos, galley.size());
    ui.painter().galley(pos, galley, color);
    r
}

/// Wrapped text with at most `rows` lines. Returns the painted rect.
pub fn wrap_text(ui: &Ui, pos: Pos2, text: &str, font: FontId, color: Color32, width: f32, rows: usize) -> Rect {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, width.max(1.0));
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let r = Rect::from_min_size(pos, galley.size());
    ui.painter().galley(pos, galley, color);
    r
}

pub fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x
}

/// Rounded label chip. Returns its width.
pub fn pill(ui: &Ui, pos: Pos2, text: &str, size: f32, fg: Color32, bg: Color32, boldf: bool) -> f32 {
    let font = if boldf { bold(size) } else { norm(size) };
    let g = ui.painter().layout_no_wrap(text.to_owned(), font, fg);
    let w = g.size().x + 12.0;
    let h = g.size().y + 4.0;
    let r = Rect::from_min_size(pos, egui::vec2(w, h));
    ui.painter().rect_filled(r, h / 2.0, bg);
    ui.painter().galley(pos + egui::vec2(6.0, 2.0), g, fg);
    w
}

/// Circular avatar (image or colored initial).
pub fn avatar(ui: &Ui, center: Pos2, size: f32, url: Option<&str>, name: &str) {
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    ui.painter().circle_filled(center, size / 2.0, FIELD);
    match url.filter(|u| !u.is_empty()) {
        Some(u) => {
            egui::Image::new(u.to_owned()).fit_to_exact_size(Vec2::splat(size)).corner_radius(size / 2.0).paint_at(ui, rect);
        }
        None => {
            let ch = name.chars().next().map(|c| c.to_string()).unwrap_or_default();
            ui.painter().text(center, egui::Align2::CENTER_CENTER, ch, bold(size * 0.45), SUB);
        }
    }
}

pub fn thumb(ui: &Ui, rect: Rect, url: Option<&str>, radius: f32) {
    ui.painter().rect_filled(rect, radius, FIELD);
    if let Some(u) = url.filter(|u| !u.is_empty()) {
        egui::Image::new(u.to_owned()).fit_to_exact_size(rect.size()).corner_radius(radius).paint_at(ui, rect);
    }
}

pub fn gradient_v(ui: &Ui, rect: Rect, top: Color32, bottom: Color32) {
    let mut m = epaint::Mesh::default();
    let uv = epaint::WHITE_UV;
    m.vertices.push(epaint::Vertex { pos: rect.left_top(), uv, color: top });
    m.vertices.push(epaint::Vertex { pos: rect.right_top(), uv, color: top });
    m.vertices.push(epaint::Vertex { pos: rect.right_bottom(), uv, color: bottom });
    m.vertices.push(epaint::Vertex { pos: rect.left_bottom(), uv, color: bottom });
    m.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    ui.painter().add(epaint::Shape::mesh(m));
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Menu,
    Back,
    Forward,
    Search,
    Play,
    Pause,
    Volume,
    Mute,
    Full,
    ExitFull,
    Home,
    Live,
    Category,
    Clip,
    Vod,
    Heart,
    Gear,
    Refresh,
    ChevRight,
    ChevLeft,
    Chat,
    Wide,
}

pub fn draw_icon(ui: &Ui, kind: Icon, c: Pos2, s: f32, col: Color32) {
    let p = ui.painter();
    let st = Stroke::new(2.0, col);
    let pt = |x: f32, y: f32| Pos2::new(c.x + x * s, c.y + y * s);
    let line = |a: Pos2, b: Pos2| {
        p.line_segment([a, b], st);
    };
    match kind {
        Icon::Menu => {
            for y in [-0.6, 0.0, 0.6] {
                line(pt(-0.8, y), pt(0.8, y));
            }
        }
        Icon::Back => {
            line(pt(0.8, 0.0), pt(-0.8, 0.0));
            line(pt(-0.8, 0.0), pt(-0.1, -0.7));
            line(pt(-0.8, 0.0), pt(-0.1, 0.7));
        }
        Icon::Forward => {
            line(pt(-0.8, 0.0), pt(0.8, 0.0));
            line(pt(0.8, 0.0), pt(0.1, -0.7));
            line(pt(0.8, 0.0), pt(0.1, 0.7));
        }
        Icon::Search => {
            p.circle_stroke(pt(-0.15, -0.15), s * 0.6, st);
            line(pt(0.3, 0.3), pt(0.85, 0.85));
        }
        Icon::Play => {
            p.add(epaint::Shape::convex_polygon(vec![pt(-0.55, -0.8), pt(-0.55, 0.8), pt(0.8, 0.0)], col, Stroke::NONE));
        }
        Icon::Pause => {
            p.rect_filled(Rect::from_min_max(pt(-0.6, -0.75), pt(-0.15, 0.75)), 1.0, col);
            p.rect_filled(Rect::from_min_max(pt(0.15, -0.75), pt(0.6, 0.75)), 1.0, col);
        }
        Icon::Volume | Icon::Mute => {
            p.rect_filled(Rect::from_min_max(pt(-0.9, -0.3), pt(-0.5, 0.3)), 0.0, col);
            p.add(epaint::Shape::convex_polygon(vec![pt(-0.5, -0.3), pt(0.0, -0.75), pt(0.0, 0.75), pt(-0.5, 0.3)], col, Stroke::NONE));
            if kind == Icon::Volume {
                line(pt(0.35, -0.35), pt(0.5, -0.1));
                line(pt(0.5, -0.1), pt(0.5, 0.1));
                line(pt(0.5, 0.1), pt(0.35, 0.35));
                line(pt(0.6, -0.65), pt(0.85, -0.2));
                line(pt(0.85, -0.2), pt(0.85, 0.2));
                line(pt(0.85, 0.2), pt(0.6, 0.65));
            } else {
                line(pt(0.3, -0.35), pt(0.85, 0.35));
                line(pt(0.3, 0.35), pt(0.85, -0.35));
            }
        }
        Icon::Full => {
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                line(pt(sx * 0.85, sy * 0.85), pt(sx * 0.3, sy * 0.85));
                line(pt(sx * 0.85, sy * 0.85), pt(sx * 0.85, sy * 0.3));
            }
        }
        Icon::ExitFull => {
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                line(pt(sx * 0.3, sy * 0.3), pt(sx * 0.85, sy * 0.3));
                line(pt(sx * 0.3, sy * 0.3), pt(sx * 0.3, sy * 0.85));
            }
        }
        Icon::Home => {
            p.add(epaint::Shape::convex_polygon(vec![pt(-0.95, -0.05), pt(0.0, -0.9), pt(0.95, -0.05)], col, Stroke::NONE));
            p.rect_filled(Rect::from_min_max(pt(-0.65, -0.05), pt(0.65, 0.85)), 1.0, col);
        }
        Icon::Live => {
            p.circle_stroke(c, s * 0.85, st);
            p.circle_filled(c, s * 0.35, col);
        }
        Icon::Category => {
            for (x, y) in [(-0.85, -0.85), (0.1, -0.85), (-0.85, 0.1), (0.1, 0.1)] {
                p.rect_filled(Rect::from_min_max(pt(x, y), pt(x + 0.75, y + 0.75)), 2.0, col);
            }
        }
        Icon::Clip => {
            p.rect_stroke(Rect::from_min_max(pt(-0.85, -0.65), pt(0.85, 0.65)), 4.0, st, egui::StrokeKind::Inside);
            p.add(epaint::Shape::convex_polygon(vec![pt(-0.2, -0.3), pt(-0.2, 0.3), pt(0.3, 0.0)], col, Stroke::NONE));
        }
        Icon::Vod => {
            p.circle_stroke(c, s * 0.85, st);
            p.add(epaint::Shape::convex_polygon(vec![pt(-0.2, -0.4), pt(-0.2, 0.4), pt(0.45, 0.0)], col, Stroke::NONE));
        }
        Icon::Heart => {
            let mut v = Vec::new();
            for i in 0..40 {
                let t = i as f32 / 40.0 * std::f32::consts::TAU;
                let x = 16.0 * t.sin().powi(3);
                let y = -(13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos());
                v.push(pt(x / 17.0 * 0.95, y / 17.0 * 0.95 + 0.05));
            }
            p.add(epaint::Shape::convex_polygon(v, col, Stroke::NONE));
        }
        Icon::Gear => {
            p.circle_stroke(c, s * 0.5, st);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let d = Vec2::angled(a);
                p.line_segment([c + d * s * 0.7, c + d * s * 0.95], Stroke::new(2.5, col));
            }
        }
        Icon::Refresh => {
            let mut prev = None;
            for i in 0..=18 {
                let a = (i as f32 / 18.0) * 4.9 + 0.5;
                let q = c + Vec2::angled(a) * s * 0.8;
                if let Some(pq) = prev {
                    p.line_segment([pq, q], st);
                }
                prev = Some(q);
            }
            let e = c + Vec2::angled(5.4) * s * 0.8;
            p.add(epaint::Shape::convex_polygon(vec![e + Vec2::new(-0.1, -0.7) * s, e + Vec2::new(0.55, 0.15) * s, e + Vec2::new(-0.55, 0.3) * s], col, Stroke::NONE));
        }
        Icon::ChevRight => {
            line(pt(-0.3, -0.7), pt(0.4, 0.0));
            line(pt(0.4, 0.0), pt(-0.3, 0.7));
        }
        Icon::ChevLeft => {
            line(pt(0.3, -0.7), pt(-0.4, 0.0));
            line(pt(-0.4, 0.0), pt(0.3, 0.7));
        }
        Icon::Wide => {
            p.rect_stroke(Rect::from_min_max(pt(-0.95, -0.6), pt(0.95, 0.6)), 3.0, st, egui::StrokeKind::Inside);
            p.rect_filled(Rect::from_min_max(pt(-0.55, -0.25), pt(0.55, 0.25)), 1.0, col);
        }
        Icon::Chat => {
            p.rect_stroke(Rect::from_min_max(pt(-0.9, -0.75), pt(0.9, 0.45)), 4.0, st, egui::StrokeKind::Inside);
            p.add(epaint::Shape::convex_polygon(vec![pt(-0.4, 0.4), pt(-0.5, 0.95), pt(0.1, 0.4)], col, Stroke::NONE));
        }
    }
}

/// Round icon button in `rect`. Greyed (and inert) when `enabled` is false.
pub fn icon_btn(ui: &mut Ui, rect: Rect, kind: Icon, enabled: bool, tip: &str) -> Response {
    let id = ui.scope_id().with(("icon_btn", rect.min.x as i32, rect.min.y as i32));
    let r = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    if enabled && r.hovered() {
        ui.painter().rect_filled(rect, rect.height() / 2.0, with_alpha(Color32::WHITE, 28));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let col = if enabled { TEXT } else { DIM };
    draw_icon(ui, kind, rect.center(), rect.height() * 0.25, col);
    if !tip.is_empty() {
        return r.on_hover_text(tip);
    }
    r
}

/// Thin horizontal slider (0..=1). Returns (changed, released).
pub fn mini_slider(ui: &mut Ui, rect: Rect, value: &mut f32) -> (bool, bool) {
    let id = ui.scope_id().with(("mini_slider", rect.min.x as i32, rect.min.y as i32));
    let r = ui.interact(rect, id, Sense::click_and_drag());
    let mut changed = false;
    if r.dragged() || r.clicked() {
        if let Some(p) = r.interact_pointer_pos() {
            let v = ((p.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
            if (v - *value).abs() > f32::EPSILON {
                *value = v;
                changed = true;
            }
        }
    }
    let cy = rect.center().y;
    let track = Rect::from_min_max(Pos2::new(rect.left(), cy - 2.0), Pos2::new(rect.right(), cy + 2.0));
    ui.painter().rect_filled(track, 2.0, with_alpha(Color32::WHITE, 70));
    let x = rect.left() + rect.width() * (*value).clamp(0.0, 1.0);
    ui.painter().rect_filled(Rect::from_min_max(track.min, Pos2::new(x, track.max.y)), 2.0, Color32::WHITE);
    ui.painter().circle_filled(Pos2::new(x, cy), if r.hovered() || r.dragged() { 6.5 } else { 5.0 }, Color32::WHITE);
    (changed, r.drag_stopped() || r.clicked())
}

/// Text button chip. Returns click response.
pub fn chip_btn(ui: &mut Ui, rect: Rect, text: &str, fg: Color32, bg: Color32, size: f32, boldf: bool) -> Response {
    let id = ui.scope_id().with(("chip", rect.min.x as i32, rect.min.y as i32, text));
    let r = ui.interact(rect, id, Sense::click());
    let fill = if r.hovered() { lighten(bg) } else { bg };
    ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, if boldf { bold(size) } else { norm(size) }, fg);
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r
}

pub fn lighten(c: Color32) -> Color32 {
    let f = |v: u8| (v as u16 + 28).min(255) as u8;
    Color32::from_rgba_unmultiplied(f(c.r()), f(c.g()), f(c.b()), c.a())
}

pub fn fmt_dur(sec: i64) -> String {
    let (h, m, s) = (sec / 3600, sec / 60 % 60, sec % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn fmt_num(n: i64) -> String {
    if n >= 10000 {
        format!("{:.1}만", n as f64 / 10000.0)
    } else if n >= 1000 {
        let s = n.to_string();
        format!("{},{}", &s[..s.len() - 3], &s[s.len() - 3..])
    } else {
        n.to_string()
    }
}

pub fn name_color(name: &str, given: Option<&str>) -> Color32 {
    if let Some(g) = given {
        let h = g.trim_start_matches('#');
        if h.len() == 6 {
            if let Ok(v) = u32::from_str_radix(h, 16) {
                return Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
            }
        }
    }
    const PAL: [Color32; 8] = [
        Color32::from_rgb(0x8b, 0xc5, 0xff),
        Color32::from_rgb(0xff, 0x9f, 0x9f),
        Color32::from_rgb(0xb6, 0x9c, 0xff),
        Color32::from_rgb(0x7e, 0xe0, 0xa0),
        Color32::from_rgb(0xff, 0xc4, 0x80),
        Color32::from_rgb(0xf0, 0x9c, 0xe0),
        Color32::from_rgb(0x70, 0xd8, 0xe0),
        Color32::from_rgb(0xd8, 0xe0, 0x70),
    ];
    let h = name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    PAL[(h % 8) as usize]
}
