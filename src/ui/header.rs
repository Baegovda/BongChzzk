//! Top bar: menu, history arrows, CHZZK wordmark, search box, user area.
use super::theme::*;
use super::{Act, App, Screen, Tab};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Vec2};

impl App {
    pub(super) fn header(&mut self, ui: &mut egui::Ui) {
        let watching = self.watch.is_some();
        egui::Panel::top("header")
            .exact_size(52.0)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::symmetric(14, 0)))
            .show(ui, |ui| {
                let full = ui.max_rect();
                let cy = full.center().y;
                let mut x = full.left();
                // empty header area drags the window; double click maximizes
                let drag = ui.interact(full, ui.scope_id().with("drag"), Sense::click_and_drag());
                if drag.drag_started() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if drag.double_clicked() {
                    let m = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!m));
                }
                let btn = |x: f32| Rect::from_center_size(Pos2::new(x + 18.0, cy), Vec2::splat(36.0));
                if !watching {
                    if icon_btn(ui, btn(x), Icon::Menu, true, "메뉴 접기·펴기").clicked() {
                        self.push(Act::ToggleSide);
                    }
                    x += 42.0;
                }
                if icon_btn(ui, btn(x), Icon::Back, self.hist.can_back(), "뒤로 (마우스 뒤로 버튼)").clicked() {
                    self.push(Act::Back);
                }
                x += 38.0;
                if icon_btn(ui, btn(x), Icon::Forward, self.hist.can_forward(), "앞으로 (마우스 앞으로 버튼)").clicked() {
                    self.push(Act::Forward);
                }
                x += 46.0;
                // wordmark
                let logo = Rect::from_min_size(Pos2::new(x, cy - 16.0), Vec2::new(112.0, 32.0));
                let lr = ui.interact(logo, ui.scope_id().with("logo"), Sense::click());
                ui.painter().text(logo.left_center(), Align2::LEFT_CENTER, "CHZZK", bold(22.0), GREEN);
                if lr.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if lr.clicked() {
                    self.push(Act::Nav(Screen::Tab(Tab::Recommended)));
                }
                x = logo.right() + 20.0;

                // right side (measured from the right edge)
                let mut rx = full.right();
                // window buttons (minimize, maximize, close)
                for (i, kind) in [0usize, 1, 2].iter().enumerate() {
                    let r = Rect::from_min_size(Pos2::new(rx - 40.0 * (i as f32 + 1.0), full.top()), Vec2::new(40.0, 52.0));
                    let resp = ui.interact(r, ui.scope_id().with(("winbtn", *kind)), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 0.0, if *kind == 0 { Color32::from_rgb(196, 43, 28) } else { with_alpha(Color32::WHITE, 28) });
                    }
                    let c = r.center();
                    let st = egui::Stroke::new(1.3, TEXT);
                    match kind {
                        2 => { ui.painter().line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(5.0, 0.0)], st); }
                        1 => { ui.painter().rect_stroke(Rect::from_center_size(c, Vec2::splat(10.0)), 0.0, st, egui::StrokeKind::Inside); }
                        _ => {
                            ui.painter().line_segment([c + Vec2::new(-5.0, -5.0), c + Vec2::new(5.0, 5.0)], st);
                            ui.painter().line_segment([c + Vec2::new(-5.0, 5.0), c + Vec2::new(5.0, -5.0)], st);
                        }
                    }
                    if resp.clicked() {
                        let cmd = match kind {
                            2 => egui::ViewportCommand::Minimized(true),
                            1 => egui::ViewportCommand::Maximized(!ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false))),
                            _ => egui::ViewportCommand::Close,
                        };
                        ui.ctx().send_viewport_cmd(cmd);
                    }
                }
                rx -= 126.0;
                let set = Rect::from_min_size(Pos2::new(rx - 64.0, cy - 16.0), Vec2::new(64.0, 32.0));
                if chip_btn(ui, set, "설정", TEXT, FIELD, 13.0, false).clicked() {
                    self.push(Act::Nav(Screen::Tab(Tab::Settings)));
                }
                rx = set.left() - 10.0;
                if !watching && icon_btn(ui, Rect::from_center_size(Pos2::new(rx - 18.0, cy), Vec2::splat(36.0)), Icon::Refresh, true, "새로고침").clicked() {
                    self.push(Act::Reload);
                }
                if !watching {
                    rx -= 46.0;
                }
                match &self.user {
                    Some(n) => {
                        let tw = text_width(ui, n, bold(13.0)).min(140.0);
                        let w = tw + 48.0;
                        let r = Rect::from_min_size(Pos2::new(rx - w, cy - 18.0), Vec2::new(w, 36.0));
                        ui.painter().rect_filled(r, 18.0, FIELD);
                        avatar(ui, Pos2::new(r.left() + 18.0, cy), 28.0, self.user_avatar.as_deref(), n);
                        fit_text(ui, Pos2::new(r.left() + 38.0, cy - 8.0), n, bold(13.0), TEXT, tw);
                        rx = r.left() - 10.0;
                    }
                    None => {
                        let r = Rect::from_min_size(Pos2::new(rx - 150.0, cy - 16.0), Vec2::new(150.0, 32.0));
                        ui.painter().rect_stroke(r, 16.0, egui::Stroke::new(1.0, with_alpha(GREEN, 140)), egui::StrokeKind::Inside);
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, "로그인 안 됨", norm(13.0), GREEN);
                        ui.interact(r, ui.scope_id().with("loginhint"), Sense::hover()).on_hover_text("BongExtend가 로그인 정보를 보내 주면 자동으로 로그인돼요");
                        rx = r.left() - 10.0;
                    }
                }

                // search box
                let avail = (rx - x).max(120.0);
                let w = avail.min(560.0);
                let cx = (x + rx) / 2.0;
                let sr = Rect::from_center_size(Pos2::new(cx.max(x + w / 2.0), cy), Vec2::new(w, 36.0));
                ui.painter().rect_filled(sr, 18.0, FIELD);
                draw_icon(ui, Icon::Search, Pos2::new(sr.right() - 22.0, cy), 8.0, SUB);
                let te = egui::TextEdit::singleline(&mut self.search_text)
                    .frame(egui::Frame::NONE)
                    .hint_text(egui::RichText::new("채널, 라이브 검색").color(DIM))
                    .margin(egui::Margin::symmetric(18, 10))
                    .vertical_align(egui::Align::Center)
                    .text_color(TEXT)
                    .desired_width(sr.width() - 48.0);
                let resp = ui.put(Rect::from_min_size(sr.min, Vec2::new(sr.width() - 44.0, sr.height())), te);
                if resp.has_focus() {
                    ui.painter().rect_stroke(sr, 18.0, egui::Stroke::new(1.5, GREEN), egui::StrokeKind::Inside);
                }
                let sbtn = Rect::from_min_size(Pos2::new(sr.right() - 44.0, sr.top()), Vec2::new(44.0, 36.0));
                let go = ui.interact(sbtn, ui.scope_id().with("searchgo"), Sense::click()).clicked();
                if (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) || go {
                    let q = self.search_text.trim().to_string();
                    if !q.is_empty() {
                        self.push(Act::Nav(Screen::Search(q)));
                    }
                }
                // bottom hairline
                ui.painter().line_segment([Pos2::new(full.left() - 14.0, full.bottom()), Pos2::new(full.right() + 14.0, full.bottom())], egui::Stroke::new(1.0, LINE));
                let _ = Color32::WHITE;
            });
    }
}
