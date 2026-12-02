//! Card widgets (live / video / category) drawn with the painter, plus a responsive grid.
use super::theme::*;
use crate::api::{Category, LiveSummary};
use eframe::egui::{self, Color32, Pos2, Rect, Response, Sense, Ui, Vec2};

/// Display data of a VOD or clip card.
#[derive(Clone)]
pub struct Media {
    pub key: String,
    pub title: String,
    pub thumb: String,
    pub name: String,
    pub avatar: String,
    pub dur: String,
    pub sub: String,
    pub clip: bool,
}

pub fn live_h(w: f32) -> f32 {
    w * 9.0 / 16.0 + 74.0
}
pub fn media_h(w: f32) -> f32 {
    w * 9.0 / 16.0 + 96.0
}
pub fn cat_h(w: f32) -> f32 {
    w * 4.0 / 3.0 + 52.0
}

fn card_response(ui: &mut Ui, rect: Rect, salt: impl std::hash::Hash + std::fmt::Debug) -> Response {
    let id = ui.scope_id().with(("card", salt));
    let r = ui.interact(rect, id, Sense::click());
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r
}

pub fn live_badge(ui: &Ui, pos: Pos2) -> f32 {
    pill(ui, pos, "LIVE", 11.0, Color32::WHITE, RED, true)
}

pub fn viewers_chip(ui: &Ui, pos: Pos2, n: i64) -> f32 {
    pill(ui, pos, &format!("{}명 시청", fmt_num(n)), 12.0, Color32::WHITE, with_alpha(Color32::BLACK, 170), false)
}

pub fn live_card(ui: &mut Ui, rect: Rect, l: &LiveSummary, salt: usize) -> Response {
    let r = card_response(ui, rect, ("live", salt, l.live_id));
    let w = rect.width();
    let th = Rect::from_min_size(rect.min, Vec2::new(w, w * 9.0 / 16.0));
    let thumb_url = l.thumbnail(480);
    thumb(ui, th, thumb_url.as_deref(), 12.0);
    if r.hovered() {
        ui.painter().rect_filled(th, 12.0, with_alpha(Color32::WHITE, 22));
    }
    live_badge(ui, th.left_top() + Vec2::new(8.0, 8.0));
    viewers_chip(ui, th.left_bottom() + Vec2::new(8.0, -26.0), l.concurrent_user_count);
    if l.adult {
        pill(ui, th.right_top() + Vec2::new(-30.0, 8.0), "19", 11.0, Color32::WHITE, RED, true);
    }
    let name = l.channel.as_ref().map(|c| c.channel_name.as_str()).unwrap_or("");
    let img = l.channel.as_ref().and_then(|c| c.channel_image_url.as_deref());
    let y = th.bottom() + 12.0;
    avatar(ui, Pos2::new(rect.left() + 18.0, y + 18.0), 36.0, img, name);
    let tx = rect.left() + 46.0;
    let tw = w - 50.0;
    fit_text(ui, Pos2::new(tx, y), &l.live_title, bold(14.0), TEXT, tw);
    fit_text(ui, Pos2::new(tx, y + 20.0), name, norm(12.5), SUB, tw);
    let mut x = tx;
    let cat = l.live_category_value.as_deref().unwrap_or("");
    if !cat.is_empty() {
        let cw = text_width(ui, cat, norm(12.0)).min(tw * 0.6);
        fit_text(ui, Pos2::new(x, y + 38.0), cat, norm(12.0), GREEN, cw);
        x += cw + 8.0;
    }
    for t in l.tags.iter().take(3) {
        let tw2 = text_width(ui, t, norm(11.0)) + 12.0;
        if x + tw2 > rect.right() {
            break;
        }
        x += pill(ui, Pos2::new(x, y + 38.0), t, 11.0, SUB, FIELD, false) + 5.0;
    }
    r
}

pub fn media_card(ui: &mut Ui, rect: Rect, m: &Media, salt: usize) -> Response {
    let r = card_response(ui, rect, ("media", salt, &m.key));
    let w = rect.width();
    let th = Rect::from_min_size(rect.min, Vec2::new(w, w * 9.0 / 16.0));
    thumb(ui, th, Some(&m.thumb), 12.0);
    if r.hovered() {
        ui.painter().rect_filled(th, 12.0, with_alpha(Color32::WHITE, 22));
    }
    if !m.dur.is_empty() {
        let tw = text_width(ui, &m.dur, norm(12.0)) + 12.0;
        pill(ui, th.right_bottom() + Vec2::new(-tw - 8.0, -26.0), &m.dur, 12.0, Color32::WHITE, with_alpha(Color32::BLACK, 170), false);
    }
    if m.clip {
        pill(ui, th.left_top() + Vec2::new(8.0, 8.0), "CLIP", 11.0, Color32::BLACK, GREEN, true);
    }
    let y = th.bottom() + 10.0;
    wrap_text(ui, Pos2::new(rect.left(), y), &m.title, bold(14.0), TEXT, w, 2);
    let y2 = y + 40.0;
    avatar(ui, Pos2::new(rect.left() + 10.0, y2 + 10.0), 20.0, Some(&m.avatar), &m.name);
    fit_text(ui, Pos2::new(rect.left() + 26.0, y2 + 2.0), &m.name, norm(12.5), SUB, w - 26.0);
    fit_text(ui, Pos2::new(rect.left(), y2 + 24.0), &m.sub, norm(12.0), DIM, w);
    r
}

pub fn category_card(ui: &mut Ui, rect: Rect, c: &Category, salt: usize) -> Response {
    let r = card_response(ui, rect, ("cat", salt, &c.category_id));
    let w = rect.width();
    let ph = Rect::from_min_size(rect.min, Vec2::new(w, w * 4.0 / 3.0));
    thumb(ui, ph, c.poster_image_url.as_deref(), 10.0);
    if r.hovered() {
        ui.painter().rect_stroke(ph, 10.0, egui::Stroke::new(2.0, GREEN), egui::StrokeKind::Inside);
    }
    if c.new_category {
        pill(ui, ph.left_top() + Vec2::new(6.0, 6.0), "NEW", 10.0, Color32::BLACK, GREEN, true);
    }
    let y = ph.bottom() + 8.0;
    fit_text(ui, Pos2::new(rect.left() + 2.0, y), &c.category_value, bold(14.0), TEXT, w - 4.0);
    fit_text(ui, Pos2::new(rect.left() + 2.0, y + 20.0), &format!("{}명 시청 · 라이브 {}", fmt_num(c.concurrent_user_count), c.open_live_count), norm(12.0), SUB, w - 4.0);
    r
}

/// Columns and card width for a responsive grid.
pub fn grid_dims(avail: f32, min_w: f32, gap: f32) -> (usize, f32) {
    let cols = (((avail + gap) / (min_w + gap)).floor() as usize).max(1);
    let w = (avail - gap * (cols as f32 - 1.0)) / cols as f32;
    (cols, w)
}

/// Lay out `n` cards in rows; `draw(ui, rect, index)` returns the card response.
/// Returns the clicked index. `limit_rows` caps the number of rows shown.
pub fn grid(ui: &mut Ui, n: usize, min_w: f32, card_h: impl Fn(f32) -> f32, limit_rows: Option<usize>, mut draw: impl FnMut(&mut Ui, Rect, usize) -> Response) -> Option<usize> {
    let gap = 16.0;
    let avail = ui.available_width();
    let (cols, w) = grid_dims(avail, min_w, gap);
    let h = card_h(w);
    let mut clicked = None;
    let mut i = 0;
    let mut rows = 0;
    while i < n {
        if let Some(l) = limit_rows {
            if rows >= l {
                break;
            }
        }
        let (row, _) = ui.allocate_exact_size(Vec2::new(avail, h), Sense::hover());
        if ui.is_rect_visible(row) {
            for c in 0..cols {
                let idx = i + c;
                if idx >= n {
                    break;
                }
                let rect = Rect::from_min_size(Pos2::new(row.left() + c as f32 * (w + gap), row.top()), Vec2::new(w, h));
                if draw(ui, rect, idx).clicked() {
                    clicked = Some(idx);
                }
            }
        }
        ui.add_space(8.0);
        i += cols;
        rows += 1;
    }
    clicked
}

/// How many cards fit in `rows` rows for the current width.
pub fn cap(ui: &Ui, min_w: f32, rows: usize) -> usize {
    grid_dims(ui.available_width(), min_w, 16.0).0 * rows
}
