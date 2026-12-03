//! Watch page: big player with overlay controls, info under the video, chat on the right.
use super::theme::*;
use super::{Act, App, Screen, Tab};
use crate::api::{Clip, Video};
use crate::features::buffer_recovery as br;
use crate::player::PlayerState;
use eframe::egui::{self, Align, Align2, Color32, Layout, Pos2, Rect, Sense, Vec2};
use std::time::{Duration, Instant};

fn now_ms() -> u64 {
    super::now_ms()
}

impl App {
    pub(super) fn watch_page(&mut self, ui_root: &mut egui::Ui) {
        let ctx = ui_root.ctx().clone();
        let fs = self.fullscreen;
        // keyboard (VOD)
        if let Some(w) = self.watch.as_mut() {
            if w.vod && self.settings.arrow_seek && !ctx.egui_wants_keyboard_input() {
                let st = w.player.status();
                let step = self.settings.seek_seconds as f64;
                if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft) && !i.modifiers.alt) {
                    w.player.seek((st.position - step).max(0.0));
                }
                if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight) && !i.modifiers.alt) {
                    w.player.seek((st.position + step).min(st.duration));
                }
                if ctx.input(|i| i.key_pressed(egui::Key::Space)) {
                    w.player.set_paused(!w.player.is_paused());
                }
            }
        }
        let is_live = self.watch.as_ref().map(|w| !w.vod).unwrap_or(false);
        if self.chat_open && is_live && !fs {
            self.chat_panel(ui_root);
        }
        let Some(w) = self.watch.as_mut() else { return };
        let mut restart = false;
        let mut toggle_fs = false;
        let mut acts: Vec<Act> = Vec::new();
        let recs = &self.recs;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(if fs { Color32::BLACK } else { BG })).show(ui_root, |ui| {
            let avail = ui.available_size();
            let ph = if fs || self.wide { avail.y } else { (avail.x * 9.0 / 16.0).min((avail.y - 260.0).max(260.0)) };
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .scroll_bar_visibility(if fs { egui::scroll_area::ScrollBarVisibility::AlwaysHidden } else { egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ph), Sense::hover());
                    w.player.paint(ui, rect);
                    let st = w.player.status();
                    if !w.quality_applied && !st.variants.is_empty() {
                        w.quality_applied = true;
                        if self.settings.lock_quality {
                            let target = self.settings.target_quality;
                            if let Some(v) = st.variants.iter().filter(|v| v.height as u32 <= target).max_by_key(|v| v.height) {
                                w.player.set_quality(Some(v.name.clone()));
                            }
                        }
                    }
                    // buffer recovery (unchanged behaviour)
                    let mut overlay_txt: Option<(String, Color32)> = None;
                    if !w.vod && !w.master_url.is_empty() {
                        let sample = br::Sample {
                            now_ms: now_ms(),
                            position_secs: st.position,
                            buffering: matches!(st.state, PlayerState::Loading | PlayerState::Buffering),
                            user_paused: false,
                            ended: false,
                            offline: !w.status_line.is_empty(),
                            audio: br::Audio { volume: w.volume, muted: false },
                        };
                        w.recovery.cfg = self.settings.buffer_config();
                        let d = w.recovery.update(&sample);
                        match d.action {
                            Some(br::Action::Recover { step, restore }) => {
                                w.volume = restore.volume;
                                match step {
                                    br::Step::Replay | br::Step::RestartPlayer => {
                                        w.player.set_volume(w.volume);
                                        w.player.play_hls(w.master_url.clone());
                                    }
                                    _ => restart = true,
                                }
                                if self.settings.recovery_toast {
                                    w.reco_msg = Some(step.label_ko().to_string());
                                }
                            }
                            Some(br::Action::RestoreAudio(a)) => {
                                w.volume = a.volume;
                                w.player.set_volume(a.volume);
                            }
                            None => {}
                        }
                        if let Some(o) = d.overlay {
                            let t = if o.busy { format!("버퍼링 복구 중… ({})", o.step.label_ko()) } else { format!("버퍼링: {}초 뒤 다시 시도 ({})", (o.remaining_ms + 999) / 1000, o.step.label_ko()) };
                            overlay_txt = Some((t, Color32::from_rgb(255, 220, 120)));
                        } else if let Some(m) = &w.reco_msg {
                            overlay_txt = Some((format!("자동 복구 실행: {m}"), with_alpha(Color32::WHITE, 170)));
                        }
                    }
                    let paused = w.vod && w.player.is_paused();
                    // pointer activity / control visibility
                    let hovering = ui.rect_contains_pointer(rect);
                    if hovering && ctx.input(|i| i.pointer.delta() != Vec2::ZERO || i.pointer.any_pressed()) {
                        w.last_move = Instant::now();
                    }
                    let popup = egui::Popup::is_any_open(&ctx);
                    let show_ctl = (hovering && w.last_move.elapsed() < Duration::from_millis(2800)) || popup || paused || w.seek_drag.is_some();
                    if hovering && !popup {
                        ctx.request_repaint_after(Duration::from_millis(2900));
                    }
                    let vr = ui.interact(rect, ui.scope_id().with("video_click"), Sense::click_and_drag());
                    // dragging the video moves the window (the header is hidden in wide mode)
                    if vr.drag_started() && !fs {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if vr.clicked() && w.vod {
                        w.player.set_paused(!w.player.is_paused());
                    }
                    if vr.double_clicked() {
                        toggle_fs = true;
                    }
                    if fs && !show_ctl {
                        ctx.set_cursor_icon(egui::CursorIcon::None);
                    }
                    // viewers + status text
                    if self.settings.viewer_overlay && !w.vod && !show_ctl {
                        { let t = format!("{}명", fmt_num(w.viewers)); pill(ui, rect.left_top() + Vec2::new(6.0, 8.0), &t, 11.0, Color32::WHITE, with_alpha(Color32::BLACK, 150), false); }
                        { let q = st.quality.clone().unwrap_or_default(); if !q.is_empty() { let lr = Rect::from_min_size(Pos2::new(rect.right() - 54.0, rect.top() + 8.0), Vec2::new(46.0, 18.0)); ui.painter().rect_filled(lr, 3.0, RED); ui.painter().text(lr.center(), Align2::CENTER_CENTER, q, bold(10.5), Color32::WHITE); } }
                    }
                    if let Some((t, c)) = overlay_txt {
                        let y = if show_ctl { 60.0 } else { 12.0 };
                        let wd = text_width(ui, &t, norm(14.0)) + 16.0;
                        ui.painter().rect_filled(Rect::from_min_size(rect.left_top() + Vec2::new(12.0, y), Vec2::new(wd, 26.0)), 13.0, with_alpha(Color32::BLACK, 150));
                        ui.painter().text(rect.left_top() + Vec2::new(20.0, y + 13.0), Align2::LEFT_CENTER, t, norm(14.0), c);
                    }
                    if w.offline {
                        offline_screen(ui, rect, &w.name, recs, &mut acts);
                    }
                    let msg = if w.offline {
                        None
                    } else if !w.status_line.is_empty() {
                        Some(w.status_line.clone())
                    } else {
                        match &st.state {
                            PlayerState::Loading => Some("영상 불러오는 중…".to_string()),
                            PlayerState::Buffering => Some("버퍼링…".to_string()),
                            PlayerState::Error(e) => Some(format!("재생 오류: {e}")),
                            _ => None,
                        }
                    };
                    if let Some(m) = msg {
                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, m, bold(18.0), Color32::WHITE);
                    }
                    if paused && !show_ctl {
                        draw_icon(ui, Icon::Pause, rect.center(), 22.0, with_alpha(Color32::WHITE, 200));
                    }

                    if show_ctl {
                        // top gradient with title
                        gradient_v(ui, Rect::from_min_size(rect.min, Vec2::new(rect.width(), 74.0)), with_alpha(Color32::BLACK, 170), with_alpha(Color32::BLACK, 0));
                        let tx = if w.vod { 18.0 } else { 62.0 };
                        if !w.vod {
                            let c = rect.left_top() + Vec2::new(34.0, 30.0);
                            ui.painter().circle_filled(c, 20.0, Color32::from_gray(50));
                            ui.painter().circle_stroke(c, 20.0, egui::Stroke::new(1.5, Color32::from_gray(90)));
                            let lr = Rect::from_center_size(c + Vec2::new(0.0, 19.0), Vec2::new(26.0, 12.0));
                            ui.painter().rect_filled(lr, 3.0, RED);
                            ui.painter().text(lr.center(), Align2::CENTER_CENTER, "LIVE", bold(9.0), Color32::WHITE);
                        }
                        fit_text(ui, rect.left_top() + Vec2::new(tx, 12.0), &w.title, bold(14.0), Color32::WHITE, rect.width() - 220.0);
                        fit_text(ui, rect.left_top() + Vec2::new(tx, 34.0), &w.name, bold(13.0), Color32::WHITE, rect.width() - 220.0);
                        if !w.vod {
                            let t = format!("{}명 시청 중", fmt_num(w.viewers));
                            ui.painter().text(rect.left_top() + Vec2::new(tx, 54.0), Align2::LEFT_CENTER, t, norm(11.5), with_alpha(Color32::WHITE, 190));
                            let q = st.quality.clone().unwrap_or_else(|| "자동".into());
                            let wd = text_width(ui, &q, norm(11.0)) + 16.0;
                            ui.painter().text(Pos2::new(rect.right() - 16.0 - wd / 2.0, rect.top() + 10.0), Align2::CENTER_CENTER, q, norm(10.5), with_alpha(Color32::WHITE, 200));
                            let lr = Rect::from_min_size(Pos2::new(rect.right() - 16.0 - 48.0, rect.top() + 18.0), Vec2::new(48.0, 20.0));
                            ui.painter().rect_filled(lr, 4.0, RED);
                            ui.painter().text(lr.center(), Align2::CENTER_CENTER, "LIVE", bold(12.0), Color32::WHITE);
                        }
                        gradient_v(ui, Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 96.0), rect.right_bottom()), with_alpha(Color32::BLACK, 0), with_alpha(Color32::BLACK, 190));
                        // seek bar (VOD)
                        let by = rect.bottom() - 28.0;
                        if w.vod && st.duration > 0.0 {
                            let sb = Rect::from_min_max(Pos2::new(rect.left() + 16.0, rect.bottom() - 72.0), Pos2::new(rect.right() - 16.0, rect.bottom() - 54.0));
                            let r = ui.interact(sb, ui.scope_id().with("seekbar"), Sense::click_and_drag());
                            if r.dragged() || r.clicked() {
                                if let Some(p) = r.interact_pointer_pos() {
                                    let f = ((p.x - sb.left()) / sb.width()).clamp(0.0, 1.0) as f64;
                                    w.seek_drag = Some(f * st.duration);
                                }
                            }
                            if r.drag_stopped() || r.clicked() {
                                if let Some(t) = w.seek_drag.take() {
                                    w.player.seek(t);
                                }
                            }
                            let pos = w.seek_drag.unwrap_or(st.position);
                            let f = (pos / st.duration).clamp(0.0, 1.0) as f32;
                            let hot = r.hovered() || r.dragged();
                            let th = if hot { 6.0 } else { 4.0 };
                            let cy = sb.center().y;
                            let track = Rect::from_min_max(Pos2::new(sb.left(), cy - th / 2.0), Pos2::new(sb.right(), cy + th / 2.0));
                            ui.painter().rect_filled(track, 3.0, with_alpha(Color32::WHITE, 70));
                            let xx = sb.left() + sb.width() * f;
                            ui.painter().rect_filled(Rect::from_min_max(track.min, Pos2::new(xx, track.max.y)), 3.0, GREEN);
                            if hot {
                                ui.painter().circle_filled(Pos2::new(xx, cy), 7.0, GREEN);
                            }
                            if r.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                        }
                        // left buttons
                        let mut x = rect.left() + 10.0;
                        let b = |x: f32| Rect::from_center_size(Pos2::new(x + 18.0, by), Vec2::splat(40.0));
                        if w.vod {
                            let p = w.player.is_paused();
                            if icon_btn(ui, b(x), if p { Icon::Play } else { Icon::Pause }, true, if p { "재생" } else { "멈춤" }).clicked() {
                                w.player.set_paused(!p);
                            }
                            x += 44.0;
                        }
                        let muted = w.volume <= 0.001;
                        if icon_btn(ui, b(x), if muted { Icon::Mute } else { Icon::Volume }, true, if muted { "소리 켜기" } else { "소리 끄기" }).clicked() {
                            if muted {
                                w.volume = w.mute_prev.take().unwrap_or(1.0);
                            } else {
                                w.mute_prev = Some(w.volume);
                                w.volume = 0.0;
                            }
                            w.player.set_volume(w.volume);
                        }
                        x += 44.0;
                        let sr = Rect::from_min_size(Pos2::new(x, by - 10.0), Vec2::new(86.0, 20.0));
                        let (ch, _) = mini_slider(ui, sr, &mut w.volume);
                        if ch {
                            w.player.set_volume(w.volume);
                        }
                        x += 100.0;
                        if w.vod {
                            let t = format!("{} / {}", fmt_dur(st.position as i64), fmt_dur(st.duration as i64));
                            ui.painter().text(Pos2::new(x, by), Align2::LEFT_CENTER, t, norm(13.0), Color32::WHITE);
                        } else {
                            let lw = ui.painter().text(Pos2::new(x, by), Align2::LEFT_CENTER, "실시간", norm(12.5), Color32::WHITE).width();
                            ui.painter().circle_filled(Pos2::new(x + lw + 8.0, by), 3.0, RED);
                            ui.painter().line_segment([Pos2::new(rect.left(), rect.bottom() - 44.0), Pos2::new(rect.right(), rect.bottom() - 44.0)], egui::Stroke::new(2.0, GREEN));
                            let x = x + 24.0;
                            if self.settings.log_power_count {
                                if let Some(a) = self.log_amount {
                                    ui.painter().text(Pos2::new(x + 66.0, by), Align2::LEFT_CENTER, format!("통나무 {a}"), norm(12.5), with_alpha(Color32::WHITE, 200));
                                }
                            }
                        }
                        // right buttons
                        let mut rx = rect.right() - 10.0;
                        let fsr = Rect::from_center_size(Pos2::new(rx - 18.0, by), Vec2::splat(40.0));
                        if icon_btn(ui, fsr, if fs { Icon::ExitFull } else { Icon::Full }, true, if fs { "전체 화면 끝내기 (Esc)" } else { "전체 화면" }).clicked() {
                            toggle_fs = true;
                        }
                        rx -= 46.0;
                        if !fs {
                            let cr = Rect::from_center_size(Pos2::new(rx - 18.0, by), Vec2::splat(40.0));
                            if icon_btn(ui, cr, Icon::Wide, true, if self.wide { "좁은 화면" } else { "넓은 화면" }).clicked() {
                                self.wide = !self.wide;
                            }
                            rx -= 46.0;
                        }
                        let gr = Rect::from_center_size(Pos2::new(rx - 18.0, by), Vec2::splat(40.0));
                        let gresp = icon_btn(ui, gr, Icon::Gear, true, "설정");
                        egui::Popup::menu(&gresp).align(egui::RectAlign::TOP_END).show(|ui| {
                            ui.set_min_width(220.0);
                            if w.vod {
                                ui.label("재생 속도");
                                for sp in [0.5f32, 0.75, 1.0, 1.25, 1.5, 2.0] {
                                    if ui.selectable_label((st.speed - sp).abs() < 0.01, format!("{sp}x")).clicked() {
                                        w.player.set_speed(sp);
                                    }
                                }
                            } else {
                                ui.label("해상도");
                                if ui.selectable_label(st.quality.is_none(), "자동(최고)").clicked() {
                                    w.player.set_quality(None);
                                }
                                for v in &st.variants {
                                    if ui.selectable_label(st.quality.as_deref() == Some(v.name.as_str()), &v.name).clicked() {
                                        w.player.set_quality(Some(v.name.clone()));
                                    }
                                }
                            }
                            ui.separator();
                            if ui.checkbox(&mut self.settings.vivid, "선명한 화면").changed() {
                                self.mark_dirty_flag = true;
                            }
                            let mut hw = self.hw_accel;
                            if ui.checkbox(&mut hw, "하드웨어 가속").changed() {
                                self.hw_accel = hw;
                                self.mark_dirty_flag = true;
                                restart = true;
                            }
                        });
                    }

                    if fs {
                        return;
                    }
                    // ---- info row under the video ----
                    let (ir, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), if w.title.is_empty() && w.category.is_empty() { 92.0 } else { 148.0 }), Sense::hover());
                    let x = ir.left() + 24.0;
                    avatar(ui, Pos2::new(x + 24.0, ir.top() + 36.0), 48.0, w.avatar.as_deref(), &w.name);
                    let tx = x + 62.0;
                    let right_w = if w.vod { 0.0 } else { 170.0 };
                    let tw = ir.right() - tx - 24.0 - right_w;
                    let name = if w.name.is_empty() { "채널" } else { w.name.as_str() };
                    fit_text(ui, Pos2::new(tx, ir.top() + 20.0), name, bold(15.0), TEXT, tw.min(320.0));
                    if w.followers > 0 {
                        fit_text(ui, Pos2::new(tx, ir.top() + 42.0), &format!("팔로워 {}명", fmt_num(w.followers)), norm(12.0), SUB, 220.0);
                    }
                    if !w.vod {
                        let rr = ir.right() - 24.0;
                        if w.offline {
                            ui.painter().text(Pos2::new(rr, ir.top() + 28.0), Align2::RIGHT_CENTER, "방송 종료", bold(13.0), DIM);
                        } else {
                            let vt = format!("{}명 시청 중", fmt_num(w.viewers));
                            ui.painter().text(Pos2::new(rr, ir.top() + 28.0), Align2::RIGHT_CENTER, &vt, bold(13.0), TEXT);
                            let tw2 = text_width(ui, &vt, bold(13.0));
                            ui.painter().circle_filled(Pos2::new(rr - tw2 - 10.0, ir.top() + 28.0), 3.5, RED);
                        }
                        if !self.chat_open && !w.offline {
                            let cr = Rect::from_min_size(Pos2::new(rr - 86.0, ir.top() + 46.0), Vec2::new(86.0, 28.0));
                            if chip_btn(ui, cr, "채팅 펴기", Color32::BLACK, GREEN, 12.5, true).clicked() {
                                self.chat_open = true;
                            }
                        }
                        if st.hw_active {
                            pill(ui, Pos2::new(rr - 36.0, ir.top() + 82.0), "GPU", 11.0, GREEN, with_alpha(GREEN, 28), true);
                        }
                    }
                    let title_w = ir.right() - x - 24.0;
                    if !w.title.is_empty() {
                        fit_text(ui, Pos2::new(x, ir.top() + 88.0), &w.title, bold(17.0), TEXT, title_w);
                    }
                    let mut px = x;
                    let py = ir.top() + 118.0;
                    if !w.category.is_empty() {
                        px += pill(ui, Pos2::new(px, py), &w.category, 12.0, GREEN, with_alpha(GREEN, 28), true) + 6.0;
                    }
                    for t in w.tags.iter().take(6) {
                        let wd = text_width(ui, t, norm(12.0)) + 12.0;
                        if px + wd > x + title_w {
                            break;
                        }
                        px += pill(ui, Pos2::new(px, py), t, 12.0, SUB, FIELD, false) + 6.0;
                    }
                    let (lr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                    ui.painter().rect_filled(lr, 0.0, LINE);
                    // ---- 이 채널의 클립 ----
                    if !w.vod {
                        let (hr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::hover());
                        ui.painter().text(Pos2::new(hr.left() + 24.0, hr.bottom() - 18.0), Align2::LEFT_CENTER, "이 채널의 클립", bold(16.0), TEXT);
                        match &w.clips {
                            super::Load::Done(v) if !v.is_empty() => {
                                let cw = 208.0;
                                let ch = cw * 9.0 / 16.0 + 54.0;
                                let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ch + 8.0), Sense::hover());
                                ui.scope_builder(egui::UiBuilder::new().max_rect(row), |ui| {
                                    egui::ScrollArea::horizontal().id_salt("clips_row").auto_shrink([false, false]).show(ui, |ui| {
                                        let total = 24.0 + v.len() as f32 * (cw + 12.0) + 12.0;
                                        let (r, _) = ui.allocate_exact_size(Vec2::new(total, ch), Sense::hover());
                                        for (i, c) in v.iter().enumerate() {
                                            let cr = Rect::from_min_size(Pos2::new(r.left() + 24.0 + i as f32 * (cw + 12.0), r.top()), Vec2::new(cw, ch));
                                            if !ui.is_rect_visible(cr) {
                                                continue;
                                            }
                                            if clip_card(ui, cr, c, i).clicked() {
                                                acts.push(Act::Nav(Screen::Vod {
                                                    key: format!("clip:{}", c.clip_uid),
                                                    title: c.clip_title.clone(),
                                                    name: c.owner_channel.as_ref().map(|o| o.channel_name.clone()).unwrap_or_else(|| w.name.clone()),
                                                    avatar: c.owner_channel.as_ref().and_then(|o| o.channel_image_url.clone()).or_else(|| w.avatar.clone()).unwrap_or_default(),
                                                    clip: true,
                                                }));
                                            }
                                        }
                                    });
                                });
                            }
                            other => {
                                let t = match other {
                                    super::Load::Done(_) => "아직 클립이 없어요",
                                    super::Load::Failed(_) => "클립을 불러오지 못했어요",
                                    _ => "불러오는 중…",
                                };
                                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
                                ui.painter().text(Pos2::new(r.left() + 24.0, r.center().y), Align2::LEFT_CENTER, t, norm(13.0), DIM);
                            }
                        }
                        ui.add_space(24.0);
                    }
                });
        });
        for a in acts {
            self.push(a);
        }
        if self.mark_dirty_flag {
            self.mark_dirty_flag = false;
            self.mark_dirty();
        }
        if toggle_fs {
            self.push(Act::Fullscreen(!self.fullscreen));
        }
        if restart {
            self.push(Act::RestartWatch);
        }
    }
}

fn clip_card(ui: &mut egui::Ui, rect: Rect, c: &Clip, i: usize) -> egui::Response {
    let r = ui.interact(rect, ui.scope_id().with(("clipcard", i, &c.clip_uid)), Sense::click());
    let th = Rect::from_min_size(rect.min, Vec2::new(rect.width(), rect.width() * 9.0 / 16.0));
    thumb(ui, th, c.thumbnail_image_url.as_deref(), 10.0);
    if r.hovered() {
        ui.painter().rect_filled(th, 10.0, with_alpha(Color32::WHITE, 24));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if c.duration > 0 {
        let d = fmt_dur(c.duration);
        let wd = text_width(ui, &d, norm(11.0)) + 12.0;
        pill(ui, th.right_bottom() + Vec2::new(-wd - 6.0, -22.0), &d, 11.0, Color32::WHITE, with_alpha(Color32::BLACK, 170), false);
    }
    let y = th.bottom() + 8.0;
    wrap_text(ui, Pos2::new(rect.left(), y), &c.clip_title, bold(13.0), TEXT, rect.width(), 1);
    fit_text(ui, Pos2::new(rect.left(), y + 20.0), &format!("조회수 {}회", fmt_num(c.read_count)), norm(11.5), DIM, rect.width());
    r
}

/// Offline / ended channel: dark overlay with a short message, recommended videos and two buttons.
fn offline_screen(ui: &mut egui::Ui, rect: Rect, name: &str, recs: &[Video], acts: &mut Vec<Act>) {
    ui.painter().rect_filled(rect, 0.0, Color32::from_rgb(6, 7, 8));
    let n = if rect.height() < 430.0 { 0 } else { recs.len().min(3) };
    let cw = ((rect.width() - 80.0 - 32.0) / 3.0).clamp(120.0, 250.0);
    let ch = cw * 9.0 / 16.0 + 50.0;
    let block = 34.0 + if n > 0 { 36.0 + 22.0 + ch } else { 0.0 } + 40.0 + 34.0;
    let mut y = (rect.center().y - block / 2.0).max(rect.top() + 12.0);
    ui.painter().text(Pos2::new(rect.center().x, y + 16.0), Align2::CENTER_CENTER, "다음 라이브를 기대해주세요!", bold(22.0), TEXT);
    y += 34.0 + 36.0;
    if n > 0 {
        let total = n as f32 * cw + (n as f32 - 1.0) * 16.0;
        let x0 = rect.center().x - total / 2.0;
        let label = if name.is_empty() { "이런 영상은 어때요".to_string() } else { format!("{name} 더 보고 싶다면") };
        ui.painter().text(Pos2::new(x0, y + 8.0), Align2::LEFT_CENTER, label, bold(12.5), GREEN);
        y += 22.0;
        for (i, v) in recs.iter().take(n).enumerate() {
            let cr = Rect::from_min_size(Pos2::new(x0 + i as f32 * (cw + 16.0), y), Vec2::new(cw, ch));
            let resp = ui.interact(cr, ui.scope_id().with(("offrec", i)), Sense::click());
            let th = Rect::from_min_size(cr.min, Vec2::new(cw, cw * 9.0 / 16.0));
            thumb(ui, th, v.thumbnail_image_url.as_deref(), 10.0);
            if resp.hovered() {
                ui.painter().rect_filled(th, 10.0, with_alpha(Color32::WHITE, 24));
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let vn = v.channel.as_ref().map(|c| c.channel_name.clone()).unwrap_or_default();
            wrap_text(ui, Pos2::new(cr.left(), th.bottom() + 6.0), &v.video_title, bold(12.5), TEXT, cw, 1);
            fit_text(ui, Pos2::new(cr.left(), th.bottom() + 24.0), &vn, norm(11.5), SUB, cw);
            if resp.clicked() {
                acts.push(Act::Nav(Screen::Vod {
                    key: format!("vod:{}", v.video_no),
                    title: v.video_title.clone(),
                    name: vn,
                    avatar: v.channel.as_ref().and_then(|c| c.channel_image_url.clone()).unwrap_or_default(),
                    clip: false,
                }));
            }
        }
        y += ch + 36.0;
    }
    let bw = 130.0;
    let b1 = Rect::from_min_size(Pos2::new(rect.center().x - bw - 8.0, y), Vec2::new(bw, 34.0));
    let b2 = Rect::from_min_size(Pos2::new(rect.center().x + 8.0, y), Vec2::new(bw + 30.0, 34.0));
    if chip_btn(ui, b1, "홈으로", TEXT, FIELD, 13.0, true).clicked() {
        acts.push(Act::Nav(Screen::Tab(Tab::Recommended)));
    }
    if chip_btn(ui, b2, "다른 방송 추천 보기", TEXT, FIELD, 13.0, true).clicked() {
        acts.push(Act::Nav(Screen::Tab(Tab::Main)));
    }
}
