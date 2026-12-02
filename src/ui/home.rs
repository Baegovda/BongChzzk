//! Pages: home (hero + rows), live, categories, clips, videos, following, search, settings.
use super::cards::{self, Media};
use super::settings_view;
use super::theme::*;
use super::{live_screen, Act, App, Load, Screen, Tab};
use crate::api::{Category, Clip, FollowingItem, LiveSummary, Video};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Vec2};

fn state<T>(ui: &mut egui::Ui, load: &Load<T>) -> bool {
    match load {
        Load::None | Load::Loading => {
            ui.add_space(60.0);
            ui.vertical_centered(|ui| {
                ui.spinner();
                ui.add_space(6.0);
                ui.label(egui::RichText::new("불러오는 중…").color(SUB));
            });
            false
        }
        Load::Failed(e) => {
            ui.add_space(40.0);
            ui.label(egui::RichText::new(format!("불러오지 못했어요: {e}")).color(Color32::from_rgb(255, 120, 120)));
            false
        }
        Load::Done(_) => true,
    }
}

fn empty(ui: &mut egui::Ui, text: &str) {
    ui.add_space(50.0);
    ui.vertical_centered(|ui| ui.label(egui::RichText::new(text).color(SUB).size(15.0)));
}

fn title(ui: &mut egui::Ui, text: &str, sub: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(text).font(bold(24.0)).color(TEXT));
        if !sub.is_empty() {
            ui.label(egui::RichText::new(sub).color(SUB).size(14.0));
        }
    });
    ui.add_space(8.0);
}

impl App {
    pub(super) fn page(&mut self, ui: &mut egui::Ui) {
        if self.tab == Tab::Settings {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin::symmetric(28, 20)).show(ui, |ui| {
                    title(ui, "설정", "");
                    let total: u64 = self.settings.log_history.iter().filter_map(|e| e.gained).sum();
                    let mut cx = settings_view::SettingsCtx { log_total: total, log_count_now: self.log_amount, toast: String::new(), logged_in_name: self.user.clone() };
                    if settings_view::show(ui, &mut self.settings, &mut cx) {
                        self.hw_accel = self.settings.hw_accel;
                        self.chat_font = if self.settings.chat_font_size == 0 { 14.0 } else { self.settings.chat_font_size as f32 };
                        self.mark_dirty();
                    }
                });
            });
            return;
        }
        self.page_ro(ui);
    }

    fn page_ro(&self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(("page", self.tab as u8)).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(28, 20)).show(ui, |ui| {
                match self.tab {
                    Tab::Recommended => self.home_page(ui),
                    Tab::Main => {
                        title(ui, "라이브", "지금 방송 중인 채널");
                        if state(ui, &self.main) {
                            if let Load::Done(v) = &self.main {
                                self.lives(ui, v, None);
                            }
                        }
                    }
                    Tab::Following => self.following_page(ui),
                    Tab::Categories => self.categories_page(ui),
                    Tab::Vod => {
                        title(ui, "다시보기", "추천 영상");
                        if state(ui, &self.vods) {
                            if let Load::Done(v) = &self.vods {
                                self.medias(ui, &v.iter().map(video_media).collect::<Vec<_>>(), None);
                            }
                        }
                    }
                    Tab::Clips => {
                        title(ui, "클립", "추천 클립");
                        if state(ui, &self.home) {
                            if let Load::Done(h) = &self.home {
                                let clips: Vec<Media> = h.recommended_contents.iter().flat_map(|g| g.clips.iter()).map(clip_media).collect();
                                if clips.is_empty() {
                                    empty(ui, "보여 줄 클립이 없어요");
                                } else {
                                    self.medias(ui, &clips, None);
                                }
                            }
                        }
                    }
                    Tab::Search => {
                        title(ui, "검색 결과", &format!("'{}'", self.search_q));
                        if state(ui, &self.search) {
                            if let Load::Done(v) = &self.search {
                                if v.is_empty() {
                                    empty(ui, "검색된 방송이 없어요");
                                } else {
                                    self.lives(ui, v, None);
                                }
                            }
                        }
                    }
                    Tab::Settings => {}
                }
                ui.add_space(30.0);
            });
        });
    }

    fn lives(&self, ui: &mut egui::Ui, lives: &[LiveSummary], rows: Option<usize>) {
        if lives.is_empty() {
            empty(ui, "방송 중인 채널이 없어요");
            return;
        }
        if let Some(i) = cards::grid(ui, lives.len(), 270.0, cards::live_h, rows, |ui, r, i| cards::live_card(ui, r, &lives[i], i)) {
            self.push(Act::Nav(live_screen(&lives[i])));
        }
    }

    fn medias(&self, ui: &mut egui::Ui, items: &[Media], rows: Option<usize>) {
        if let Some(i) = cards::grid(ui, items.len(), 270.0, cards::media_h, rows, |ui, r, i| cards::media_card(ui, r, &items[i], i)) {
            let m = &items[i];
            self.push(Act::Nav(Screen::Vod { key: m.key.clone(), title: m.title.clone(), name: m.name.clone(), avatar: m.avatar.clone(), clip: m.clip }));
        }
    }

    fn section(&self, ui: &mut egui::Ui, text: &str, more: Option<Tab>) {
        ui.add_space(14.0);
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::hover());
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, text, bold(20.0), TEXT);
        if let Some(t) = more {
            let b = Rect::from_min_size(Pos2::new(r.right() - 70.0, r.center().y - 14.0), Vec2::new(70.0, 28.0));
            if chip_btn(ui, b, "더보기", SUB, FIELD, 12.5, false).clicked() {
                self.push(Act::Nav(Screen::Tab(t)));
            }
        }
        ui.add_space(6.0);
    }

    fn home_page(&self, ui: &mut egui::Ui) {
        match &self.home {
            Load::Done(h) => {
                if !h.top_recommended_lives.is_empty() {
                    self.hero(ui, &h.top_recommended_lives);
                }
            }
            Load::Failed(_) | Load::None | Load::Loading => {
                if matches!(self.main, Load::Done(_)) {
                    // show the live list even when the recommendation call is slow or failed
                } else {
                    state(ui, &self.home);
                }
            }
        }
        if let Load::Done(v) = &self.main {
            self.section(ui, "지금 라이브", Some(Tab::Main));
            self.lives(ui, v, Some(2));
        }
        if let Load::Done(h) = &self.home {
            for g in &h.recommended_contents {
                if !g.lives.is_empty() {
                    let t = if g.title.is_empty() { "추천 라이브" } else { g.title.as_str() };
                    self.section(ui, t, None);
                    self.lives(ui, &g.lives, Some(1));
                }
                if !g.clips.is_empty() {
                    let t = if g.title.is_empty() { "추천 클립" } else { g.title.as_str() };
                    self.section(ui, t, Some(Tab::Clips));
                    self.medias(ui, &g.clips.iter().map(clip_media).collect::<Vec<_>>(), Some(1));
                }
                if !g.categories.is_empty() {
                    let t = if g.title.is_empty() { "추천 카테고리" } else { g.title.as_str() };
                    self.section(ui, t, Some(Tab::Categories));
                    self.cats(ui, &g.categories, Some(1));
                }
            }
        }
    }

    fn hero(&self, ui: &mut egui::Ui, top: &[LiveSummary]) {
        let avail = ui.available_width();
        let vw = (avail * 0.64).min(860.0);
        let vh = vw * 9.0 / 16.0;
        let (full, _) = ui.allocate_exact_size(Vec2::new(avail, vh), Sense::hover());
        let idx = self.hero_idx.get().min(top.len() - 1);
        let l = &top[idx];
        let vr = Rect::from_min_size(full.min, Vec2::new(vw, vh));
        let thumb_url = l.thumbnail(720);
        thumb(ui, vr, thumb_url.as_deref(), 16.0);
        let resp = ui.interact(vr, ui.scope_id().with("hero_thumb"), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(vr, 16.0, with_alpha(Color32::WHITE, 16));
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let w = cards::live_badge(ui, vr.left_top() + Vec2::new(14.0, 14.0));
        cards::viewers_chip(ui, vr.left_top() + Vec2::new(14.0 + w + 6.0, 13.0), l.concurrent_user_count);
        if resp.clicked() {
            self.push(Act::Nav(live_screen(l)));
        }
        let pr = Rect::from_min_max(Pos2::new(vr.right() + 14.0, full.top()), full.right_bottom());
        ui.painter().rect_filled(pr, 16.0, PANEL);
        let x = pr.left() + 22.0;
        let iw = pr.width() - 44.0;
        let name = l.channel.as_ref().map(|c| c.channel_name.as_str()).unwrap_or("");
        let img = l.channel.as_ref().and_then(|c| c.channel_image_url.as_deref());
        avatar(ui, Pos2::new(x + 20.0, pr.top() + 42.0), 40.0, img, name);
        fit_text(ui, Pos2::new(x + 52.0, pr.top() + 26.0), name, bold(15.0), TEXT, iw - 52.0);
        fit_text(ui, Pos2::new(x + 52.0, pr.top() + 46.0), l.live_category_value.as_deref().unwrap_or(""), norm(12.5), GREEN, iw - 52.0);
        let tr = wrap_text(ui, Pos2::new(x, pr.top() + 76.0), &l.live_title, bold(22.0), TEXT, iw, 3);
        let mut tx = x;
        let ty = tr.bottom() + 12.0;
        for t in l.tags.iter().take(4) {
            let tw = text_width(ui, t, norm(12.0)) + 12.0;
            if tx + tw > x + iw {
                break;
            }
            tx += pill(ui, Pos2::new(tx, ty), t, 12.0, SUB, FIELD, false) + 6.0;
        }
        let br = Rect::from_min_size(Pos2::new(x, pr.bottom() - 112.0), Vec2::new(130.0, 40.0));
        if chip_btn(ui, br, "시청하기", Color32::BLACK, GREEN, 15.0, true).clicked() {
            self.push(Act::Nav(live_screen(l)));
        }
        // selector thumbnails
        let n = top.len().min(5);
        let sw = ((iw - 6.0 * (n as f32 - 1.0)) / n as f32).min(72.0);
        let sh = sw * 9.0 / 16.0;
        for (i, t) in top.iter().take(n).enumerate() {
            let r = Rect::from_min_size(Pos2::new(x + i as f32 * (sw + 6.0), pr.bottom() - 22.0 - sh), Vec2::new(sw, sh));
            let u = t.thumbnail(270);
            thumb(ui, r, u.as_deref(), 6.0);
            let rr = ui.interact(r, ui.scope_id().with(("hero_sel", i)), Sense::click());
            if i != idx {
                ui.painter().rect_filled(r, 6.0, with_alpha(BG, 130));
            } else {
                ui.painter().rect_stroke(r, 6.0, egui::Stroke::new(2.0, GREEN), egui::StrokeKind::Inside);
            }
            if rr.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if rr.clicked() {
                self.hero_idx.set(i);
            }
        }
        ui.add_space(6.0);
    }

    fn cats(&self, ui: &mut egui::Ui, cats: &[Category], rows: Option<usize>) {
        if let Some(i) = cards::grid(ui, cats.len(), 150.0, cards::cat_h, rows, |ui, r, i| cards::category_card(ui, r, &cats[i], i)) {
            self.push(Act::Nav(Screen::Category(cats[i].clone())));
        }
    }

    fn categories_page(&self, ui: &mut egui::Ui) {
        if let Some(cat) = &self.cat_open {
            // header: poster + name + stats
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 88.0), Sense::hover());
            let pr = Rect::from_min_size(r.min, Vec2::new(66.0, 88.0));
            thumb(ui, pr, cat.poster_image_url.as_deref(), 8.0);
            fit_text(ui, Pos2::new(pr.right() + 16.0, r.top() + 14.0), &cat.category_value, bold(26.0), TEXT, r.width() - 90.0);
            fit_text(ui, Pos2::new(pr.right() + 16.0, r.top() + 52.0), &format!("{}명 시청 · 라이브 {}개", fmt_num(cat.concurrent_user_count), cat.open_live_count), norm(14.0), SUB, r.width() - 90.0);
            self.section(ui, "라이브", None);
            if state(ui, &self.cat_lives) {
                if let Load::Done(v) = &self.cat_lives {
                    self.lives(ui, v, None);
                }
            }
            return;
        }
        title(ui, "카테고리", "");
        if state(ui, &self.categories) {
            if let Load::Done(c) = &self.categories {
                self.cats(ui, c, None);
            }
        }
    }

    fn following_page(&self, ui: &mut egui::Ui) {
        title(ui, "팔로잉", "방송 중인 채널");
        match &self.side {
            Load::Failed(e) if e == "login" => {
                ui.add_space(60.0);
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new("로그인이 필요해요").font(bold(20.0)).color(TEXT));
                    ui.label(egui::RichText::new("BongExtend가 로그인 정보를 넘겨 주면 팔로우 목록이 보여요.").color(SUB));
                });
            }
            other => {
                if state(ui, other) {
                    let lives: Vec<LiveSummary> = self.side_live.iter().map(following_live).collect();
                    if lives.is_empty() {
                        empty(ui, "지금 방송 중인 팔로우가 없어요");
                    } else {
                        self.lives(ui, &lives, None);
                    }
                }
            }
        }
    }
}

fn following_live(f: &FollowingItem) -> LiveSummary {
    let mut s = f.live_info.clone().unwrap_or_default();
    if s.channel.is_none() {
        s.channel = f.channel.clone();
    }
    if s.channel_id.is_none() {
        s.channel_id = Some(f.channel_id.clone());
    }
    s
}

fn video_media(x: &Video) -> Media {
    let date: String = x.publish_date.chars().take(10).collect();
    Media {
        key: format!("vod:{}", x.video_no),
        title: x.video_title.clone(),
        thumb: x.thumbnail_image_url.clone().unwrap_or_default(),
        name: x.channel.as_ref().map(|c| c.channel_name.clone()).unwrap_or_default(),
        avatar: x.channel.as_ref().and_then(|c| c.channel_image_url.clone()).unwrap_or_default(),
        dur: fmt_dur(x.duration),
        sub: format!("조회수 {}회 · {}", fmt_num(x.read_count), date),
        clip: false,
    }
}

fn clip_media(x: &Clip) -> Media {
    let date: String = x.created_date.chars().take(10).collect();
    Media {
        key: format!("clip:{}", x.clip_uid),
        title: x.clip_title.clone(),
        thumb: x.thumbnail_image_url.clone().unwrap_or_default(),
        name: x.owner_channel.as_ref().map(|c| c.channel_name.clone()).unwrap_or_default(),
        avatar: x.owner_channel.as_ref().and_then(|c| c.channel_image_url.clone()).unwrap_or_default(),
        dur: fmt_dur(x.duration),
        sub: format!("조회수 {}회 · {}", fmt_num(x.read_count), date),
        clip: true,
    }
}
