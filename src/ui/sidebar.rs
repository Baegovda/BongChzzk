//! Left sidebar: navigation + following list (live first, offline greyed).
use super::theme::*;
use super::{Act, App, Load, Screen, Tab};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Vec2};

const NAV: [(Tab, &str, Icon); 6] = [
    (Tab::Recommended, "홈", Icon::Home),
    (Tab::Main, "라이브", Icon::Live),
    (Tab::Categories, "카테고리", Icon::Category),
    (Tab::Clips, "클립", Icon::Clip),
    (Tab::Vod, "다시보기", Icon::Vod),
    (Tab::Following, "팔로잉", Icon::Heart),
];

impl App {
    pub(super) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let collapsed = self.side_collapsed;
        let w = if collapsed { 68.0 } else { 244.0 };
        egui::Panel::left("sidebar")
            .exact_size(w)
            .resizable(false)
            .show_separator_line(true)
            .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::symmetric(8, 8)))
            .show(ui, |ui| {
                let full = ui.max_rect();
                let foot = Rect::from_min_max(Pos2::new(full.left(), full.bottom() - 44.0), full.right_bottom());
                let body = Rect::from_min_max(full.left_top(), Pos2::new(full.right(), foot.top() - 4.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("side_scroll").show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let rw = ui.available_width();
                        for (t, label, icon) in NAV {
                            let sel = self.tab == t;
                            let (r, resp) = ui.allocate_exact_size(Vec2::new(rw, 42.0), Sense::click());
                            if sel {
                                ui.painter().rect_filled(r, 10.0, FIELD);
                            } else if resp.hovered() {
                                ui.painter().rect_filled(r, 10.0, with_alpha(Color32::WHITE, 14));
                            }
                            let col = if sel { GREEN } else { TEXT };
                            if collapsed {
                                draw_icon(ui, icon, r.center(), 9.0, col);
                            } else {
                                draw_icon(ui, icon, Pos2::new(r.left() + 24.0, r.center().y), 9.0, col);
                                ui.painter().text(Pos2::new(r.left() + 48.0, r.center().y), Align2::LEFT_CENTER, label, if sel { bold(15.0) } else { norm(15.0) }, if sel { TEXT } else { SUB });
                            }
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                self.push(Act::Nav(Screen::Tab(t)));
                            }
                        }
                        ui.add_space(10.0);
                        let (lr, _) = ui.allocate_exact_size(Vec2::new(rw, 1.0), Sense::hover());
                        ui.painter().rect_filled(lr, 0.0, LINE);
                        ui.add_space(8.0);
                        if !collapsed {
                            let (hr, _) = ui.allocate_exact_size(Vec2::new(rw, 26.0), Sense::hover());
                            ui.painter().text(hr.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, "팔로잉", bold(13.0), SUB);
                            if !self.side_live.is_empty() {
                                ui.painter().text(hr.right_center() - Vec2::new(8.0, 0.0), Align2::RIGHT_CENTER, format!("방송 중 {}", self.side_live.len()), norm(12.0), GREEN);
                            }
                        }
                        self.following_rows(ui, rw, collapsed);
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
                    draw_icon(ui, Icon::Gear, Pos2::new(r.left() + 24.0, r.center().y), 9.0, col);
                    ui.painter().text(Pos2::new(r.left() + 48.0, r.center().y), Align2::LEFT_CENTER, "설정", if sel { bold(15.0) } else { norm(15.0) }, if sel { TEXT } else { SUB });
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.push(Act::Nav(Screen::Tab(Tab::Settings)));
                }
            });
    }

    fn following_rows(&self, ui: &mut egui::Ui, rw: f32, collapsed: bool) {
        match &self.side {
            Load::Failed(e) if e == "login" => {
                if !collapsed {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 70.0), Sense::hover());
                    wrap_text(ui, r.min + Vec2::new(8.0, 4.0), "로그인하면 팔로우한 채널이 여기에 보여요", norm(13.0), DIM, rw - 16.0, 3);
                }
                return;
            }
            Load::Failed(_) | Load::None | Load::Loading => {
                if !collapsed {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 30.0), Sense::hover());
                    let t = if matches!(self.side, Load::Failed(_)) { "목록을 불러오지 못했어요" } else { "불러오는 중…" };
                    ui.painter().text(r.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, t, norm(13.0), DIM);
                }
                return;
            }
            Load::Done(_) => {}
        }
        let live_ids: Vec<&str> = self.side_live.iter().map(|f| f.channel_id.as_str()).collect();
        let offline: Vec<&crate::api::FollowingItem> = self.side_all.iter().filter(|f| !live_ids.contains(&f.channel_id.as_str())).take(40).collect();
        let rows: Vec<(&crate::api::FollowingItem, bool)> = self.side_live.iter().map(|f| (f, true)).chain(offline.into_iter().map(|f| (f, false))).collect();
        if rows.is_empty() && !collapsed {
            let (r, _) = ui.allocate_exact_size(Vec2::new(rw, 30.0), Sense::hover());
            ui.painter().text(r.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, "팔로우한 채널이 없어요", norm(13.0), DIM);
        }
        for (f, live) in rows {
            let rh = if collapsed { 46.0 } else { 48.0 };
            let (r, resp) = ui.allocate_exact_size(Vec2::new(rw, rh), Sense::click());
            if !ui.is_rect_visible(r) {
                continue;
            }
            if resp.hovered() {
                ui.painter().rect_filled(r, 10.0, with_alpha(Color32::WHITE, 14));
            }
            let name = f.channel.as_ref().map(|c| c.channel_name.as_str()).unwrap_or("");
            let img = f.channel.as_ref().and_then(|c| c.channel_image_url.as_deref());
            let ac = if collapsed { r.center() } else { Pos2::new(r.left() + 26.0, r.center().y) };
            avatar(ui, ac, 34.0, img, name);
            if !live {
                ui.painter().circle_filled(ac, 17.0, with_alpha(BG, 150));
            } else if collapsed {
                ui.painter().circle_filled(ac + Vec2::new(12.0, 12.0), 5.0, RED);
                ui.painter().circle_stroke(ac + Vec2::new(12.0, 12.0), 5.0, egui::Stroke::new(1.5, BG));
            }
            if !collapsed {
                let li = f.live_info.as_ref();
                let sub = if live { li.and_then(|l| l.live_category_value.as_deref()).unwrap_or("방송 중").to_string() } else { "오프라인".to_string() };
                let tw = rw - 52.0 - if live { 62.0 } else { 6.0 };
                fit_text(ui, Pos2::new(r.left() + 50.0, r.center().y - 17.0), name, bold(14.0), if live { TEXT } else { DIM }, tw);
                fit_text(ui, Pos2::new(r.left() + 50.0, r.center().y + 2.0), &sub, norm(12.0), if live { SUB } else { DIM }, tw);
                if live {
                    let n = li.map(|l| l.concurrent_user_count).unwrap_or(0);
                    let t = fmt_num(n);
                    ui.painter().text(Pos2::new(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, &t, norm(12.5), TEXT);
                    let tw2 = text_width(ui, &t, norm(12.5));
                    ui.painter().circle_filled(Pos2::new(r.right() - 8.0 - tw2 - 9.0, r.center().y), 3.5, RED);
                }
            }
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if live && resp.clicked() {
                let li = f.live_info.clone().unwrap_or_default();
                self.push(Act::Nav(Screen::Live { id: f.channel_id.clone(), name: name.to_string(), title: li.live_title, viewers: li.concurrent_user_count }));
            } else if !live {
                resp.on_hover_text(format!("{name} (방송 안 해요)"));
            }
        }
    }
}
