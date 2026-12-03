//! Left sidebar: navigation + following list (live first, offline greyed).
use super::theme::*;
use super::{Act, App, Load, Screen, Tab};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Vec2};

const NAV: [(Tab, &str, Icon); 6] = [
    (Tab::Recommended, "홈", Icon::Home),
    (Tab::Main, "전체 방송", Icon::Live),
    (Tab::Clips, "인기 클립", Icon::Clip),
    (Tab::Categories, "카테고리", Icon::Category),
    (Tab::Vod, "다시보기", Icon::Vod),
    (Tab::Following, "팔로잉", Icon::Heart),
];

impl App {
    pub(super) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let collapsed = self.side_collapsed;
        let w = if collapsed { 64.0 } else { 224.0 };
        egui::Panel::left("sidebar")
            .exact_size(w)
            .resizable(false)
            .show_separator_line(true)
            .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::symmetric(8, 8)))
            .show(ui, |ui| {
                let full = ui.max_rect();
                let foot = Rect::from_min_max(Pos2::new(full.left(), full.bottom() - 38.0), full.right_bottom());
                let body = Rect::from_min_max(full.left_top(), Pos2::new(full.right(), foot.top() - 4.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("side_scroll").show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let rw = ui.available_width();
                        for (t, label, icon) in NAV {
                            let sel = self.tab == t;
                            let (r, resp) = ui.allocate_exact_size(Vec2::new(rw, 36.0), Sense::click());
                            if sel {
                                ui.painter().rect_filled(r, 8.0, FIELD);
                            } else if resp.hovered() {
                                ui.painter().rect_filled(r, 8.0, with_alpha(Color32::WHITE, 14));
                            }
                            let col = if sel { GREEN } else { TEXT };
                            if collapsed {
                                draw_icon(ui, icon, r.center(), 9.0, col);
                            } else {
                                draw_icon(ui, icon, Pos2::new(r.left() + 20.0, r.center().y), 7.5, col);
                                ui.painter().text(Pos2::new(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, label, if sel { bold(13.0) } else { norm(13.0) }, if sel { TEXT } else { SUB });
                            }
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                self.push(Act::Nav(Screen::Tab(t)));
                            }
                        }
                        ui.add_space(8.0);
                        if !collapsed {
                            self.section_header(ui, rw, "팔로잉 채널", 0);
                            if self.side_fol_open {
                                self.following_rows(ui, rw, false);
                            }
                            ui.add_space(8.0);
                            self.section_header(ui, rw, "인기 카테고리", 1);
                            if self.side_cat_open {
                                self.category_rows(ui, rw);
                            }
                        } else {
                            let (lr, _) = ui.allocate_exact_size(Vec2::new(rw, 1.0), Sense::hover());
                            ui.painter().rect_filled(lr, 0.0, LINE);
                            ui.add_space(8.0);
                            self.following_rows(ui, rw, true);
                        }
                    });
                });
                // footer: settings
                let sel = self.tab == Tab::Settings;
                let r = foot.shrink2(Vec2::new(0.0, 1.0));
                let resp = ui.interact(r, ui.scope_id().with("side_settings"), Sense::click());
                if sel {
                    ui.painter().rect_filled(r, 10.0, FIELD);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, 10.0, with_alpha(Color32::WHITE, 14));
                }
                let col = if sel { GREEN } else { TEXT };
                if collapsed {
                    draw_icon(ui, Icon::Gear, r.center(), 9.0, col);
                } else {
                    draw_icon(ui, Icon::Gear, Pos2::new(r.left() + 20.0, r.center().y), 7.5, col);
                    ui.painter().text(Pos2::new(r.left() + 42.0, r.center().y), Align2::LEFT_CENTER, "설정", if sel { bold(13.0) } else { norm(13.0) }, if sel { TEXT } else { SUB });
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.push(Act::Nav(Screen::Tab(Tab::Settings)));
                }
            });
    }

    /// Small section title with refresh (팔로잉 채널 only) and collapse chevron.
    fn section_header(&mut self, ui: &mut egui::Ui, rw: f32, title: &str, which: usize) {
        let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 26.0), Sense::hover());
        ui.painter().text(r.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, title, bold(11.5), SUB);
        let open = if which == 0 { self.side_fol_open } else { self.side_cat_open };
        let cb = Rect::from_center_size(Pos2::new(r.right() - 14.0, r.center().y), Vec2::splat(22.0));
        let id = ui.scope_id().with(("sec_chev", which));
        let resp = ui.interact(cb, id, Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(cb, 11.0, with_alpha(Color32::WHITE, 20));
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        // chevron drawn by hand (down when open, right when closed)
        let c = cb.center();
        let st = egui::Stroke::new(1.5, SUB);
        let (p0, p1, p2) = if open {
            (c + Vec2::new(-3.5, -1.5), c + Vec2::new(0.0, 2.0), c + Vec2::new(3.5, -1.5))
        } else {
            (c + Vec2::new(-1.5, -3.5), c + Vec2::new(2.0, 0.0), c + Vec2::new(-1.5, 3.5))
        };
        ui.painter().line_segment([p0, p1], st);
        ui.painter().line_segment([p1, p2], st);
        if resp.on_hover_text(if open { "접기" } else { "펴기" }).clicked() {
            if which == 0 {
                self.side_fol_open = !self.side_fol_open;
            } else {
                self.side_cat_open = !self.side_cat_open;
            }
        }
        if which == 0 {
            let rr = Rect::from_center_size(Pos2::new(cb.left() - 12.0, r.center().y), Vec2::splat(22.0));
            if icon_btn(ui, rr, Icon::Refresh, true, "새로고침").clicked() {
                self.push(Act::RefreshSide);
            }
        }
    }

    fn more_btn(&mut self, ui: &mut egui::Ui, rw: f32, which: usize, expanded: bool) {
        let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 28.0), Sense::hover());
        let br = Rect::from_center_size(r.center(), Vec2::new(64.0, 22.0));
        if chip_btn(ui, br, if expanded { "접기" } else { "더보기" }, SUB, FIELD, 11.5, false).clicked() {
            if which == 0 {
                self.side_fol_more = !self.side_fol_more;
            } else {
                self.side_cat_more = !self.side_cat_more;
            }
        }
    }

    fn category_rows(&mut self, ui: &mut egui::Ui, rw: f32) {
        let cats: Vec<crate::api::Category> = match &self.side_cats {
            Load::Done(v) => v.clone(),
            Load::Failed(_) => {
                let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 26.0), Sense::hover());
                ui.painter().text(r.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, "목록을 불러오지 못했어요", norm(12.0), DIM);
                return;
            }
            _ => {
                let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 26.0), Sense::hover());
                ui.painter().text(r.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, "불러오는 중…", norm(12.0), DIM);
                return;
            }
        };
        let more = self.side_cat_more;
        let shown = if more { 12 } else { 3 };
        for c in cats.iter().take(shown) {
            let (r, resp) = ui.allocate_exact_size(Vec2::new(rw, 42.0), Sense::click());
            if !ui.is_rect_visible(r) {
                continue;
            }
            if resp.hovered() {
                ui.painter().rect_filled(r, 8.0, with_alpha(Color32::WHITE, 14));
            }
            let th = Rect::from_center_size(Pos2::new(r.left() + 24.0, r.center().y), Vec2::new(24.0, 32.0));
            thumb(ui, th, c.poster_image_url.as_deref(), 4.0);
            let t = fmt_num(c.concurrent_user_count);
            let tw2 = text_width(ui, &t, norm(11.5));
            ui.painter().text(Pos2::new(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, &t, norm(11.5), SUB);
            ui.painter().circle_filled(Pos2::new(r.right() - 8.0 - tw2 - 7.0, r.center().y), 3.0, RED);
            let tw = rw - 44.0 - tw2 - 26.0;
            fit_text(ui, Pos2::new(r.left() + 44.0, r.center().y - 15.0), &c.category_value, bold(12.5), TEXT, tw);
            fit_text(ui, Pos2::new(r.left() + 44.0, r.center().y + 2.0), &format!("{}개 방송", c.open_live_count), norm(11.0), DIM, tw);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.push(Act::Nav(Screen::Category(c.clone())));
            }
        }
        if cats.len() > 3 {
            self.more_btn(ui, rw, 1, more);
        }
    }

    fn following_rows(&mut self, ui: &mut egui::Ui, rw: f32, collapsed: bool) {
        match &self.side {
            Load::Failed(e) if e == "login" => {
                if !collapsed {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 56.0), Sense::hover());
                    wrap_text(ui, r.min + Vec2::new(8.0, 4.0), "로그인하면 팔로우한 채널이 여기에 보여요", norm(12.0), DIM, rw - 16.0, 3);
                }
                return;
            }
            Load::Failed(_) | Load::None | Load::Loading => {
                if !collapsed {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 26.0), Sense::hover());
                    let t = if matches!(self.side, Load::Failed(_)) { "목록을 불러오지 못했어요" } else { "불러오는 중…" };
                    ui.painter().text(r.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, t, norm(12.0), DIM);
                }
                return;
            }
            Load::Done(_) => {}
        }
        let live_ids: Vec<&str> = self.side_live.iter().map(|f| f.channel_id.as_str()).collect();
        let offline: Vec<&crate::api::FollowingItem> = self.side_all.iter().filter(|f| !live_ids.contains(&f.channel_id.as_str())).take(40).collect();
        let all_rows: Vec<(&crate::api::FollowingItem, bool)> = self.side_live.iter().map(|f| (f, true)).chain(offline.into_iter().map(|f| (f, false))).collect();
        let total = all_rows.len();
        let more = self.side_fol_more;
        let shown = if collapsed || more { total } else { 5.min(total) };
        let rows: Vec<(&crate::api::FollowingItem, bool)> = all_rows.into_iter().take(shown).collect();
        if rows.is_empty() && !collapsed {
            let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 26.0), Sense::hover());
            ui.painter().text(r.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, "팔로우한 채널이 없어요", norm(12.0), DIM);
        }
        let mut nav: Option<Screen> = None;
        for (f, live) in rows {
            let rh = if collapsed { 44.0 } else { 42.0 };
            let (r, resp) = ui.allocate_exact_size(Vec2::new(rw, rh), Sense::click());
            if !ui.is_rect_visible(r) {
                continue;
            }
            if resp.hovered() {
                ui.painter().rect_filled(r, 8.0, with_alpha(Color32::WHITE, 14));
            }
            let name = f.channel.as_ref().map(|c| c.channel_name.as_str()).unwrap_or("");
            let img = f.channel.as_ref().and_then(|c| c.channel_image_url.as_deref());
            let ac = if collapsed { r.center() } else { Pos2::new(r.left() + 22.0, r.center().y) };
            avatar(ui, ac, 28.0, img, name);
            if !live {
                ui.painter().circle_filled(ac, 14.0, with_alpha(BG, 150));
            } else if collapsed {
                ui.painter().circle_filled(ac + Vec2::new(10.0, 10.0), 4.5, RED);
                ui.painter().circle_stroke(ac + Vec2::new(10.0, 10.0), 4.5, egui::Stroke::new(1.5, BG));
            }
            if !collapsed {
                let li = f.live_info.as_ref();
                let sub = if live { li.and_then(|l| l.live_category_value.as_deref()).unwrap_or("방송 중").to_string() } else { "오프라인".to_string() };
                let (t, tw2) = if live {
                    let t = fmt_num(li.map(|l| l.concurrent_user_count).unwrap_or(0));
                    let w2 = text_width(ui, &t, norm(11.5));
                    (t, w2)
                } else {
                    (String::new(), 0.0)
                };
                let tw = rw - 44.0 - 8.0 - if live { tw2 + 18.0 } else { 0.0 };
                fit_text(ui, Pos2::new(r.left() + 44.0, r.center().y - 15.0), name, bold(12.5), if live { TEXT } else { DIM }, tw);
                fit_text(ui, Pos2::new(r.left() + 44.0, r.center().y + 2.0), &sub, norm(11.0), if live { SUB } else { DIM }, tw);
                if live {
                    ui.painter().text(Pos2::new(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, &t, norm(11.5), SUB);
                    ui.painter().circle_filled(Pos2::new(r.right() - 8.0 - tw2 - 7.0, r.center().y), 3.0, RED);
                }
            }
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            let resp = if live { resp } else { resp.on_hover_text(format!("{name} (방송 안 해요)")) };
            if resp.clicked() {
                let li = if live { f.live_info.clone().unwrap_or_default() } else { Default::default() };
                nav = Some(Screen::Live { id: f.channel_id.clone(), name: name.to_string(), title: li.live_title, viewers: li.concurrent_user_count });
            }
        }
        if let Some(s) = nav {
            self.push(Act::Nav(s));
        }
        if !collapsed && total > 5 {
            self.more_btn(ui, rw, 0, more);
        }
    }
}
