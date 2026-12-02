//! Watch page: big player with overlay controls, info under the video, chat on the right.
use super::theme::*;
use super::{Act, App};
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
        egui::CentralPanel::default().frame(egui::Frame::new().fill(if fs { Color32::BLACK } else { BG })).show(ui_root, |ui| {
            let avail = ui.available_size();
            let ph = if fs { avail.y } else { (avail.x * 9.0 / 16.0).min((avail.y - 130.0).max(260.0)) };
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
                    let vr = ui.interact(rect, ui.scope_id().with("video_click"), Sense::click());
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
                        { let t = format!("{}명 시청", fmt_num(w.viewers)); let wd = text_width(ui, &t, norm(13.0)) + 24.0; pill(ui, rect.right_top() + Vec2::new(-wd, 12.0), &t, 13.0, Color32::WHITE, with_alpha(Color32::BLACK, 150), false); }
                    }
                    if let Some((t, c)) = overlay_txt {
                        let y = if show_ctl { 60.0 } else { 12.0 };
                        let wd = text_width(ui, &t, norm(14.0)) + 16.0;
                        ui.painter().rect_filled(Rect::from_min_size(rect.left_top() + Vec2::new(12.0, y), Vec2::new(wd, 26.0)), 13.0, with_alpha(Color32::BLACK, 150));
                        ui.painter().text(rect.left_top() + Vec2::new(20.0, y + 13.0), Align2::LEFT_CENTER, t, norm(14.0), c);
                    }
                    let msg = if !w.status_line.is_empty() {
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
                        fit_text(ui, rect.left_top() + Vec2::new(18.0, 14.0), &w.title, bold(16.0), Color32::WHITE, rect.width() - 160.0);
                        fit_text(ui, rect.left_top() + Vec2::new(18.0, 36.0), &w.name, norm(13.0), with_alpha(Color32::WHITE, 200), rect.width() - 160.0);
                        if !w.vod {
                            { let t = format!("{}명 시청", fmt_num(w.viewers)); let wd = text_width(ui, &t, norm(13.0)) + 24.0; pill(ui, rect.right_top() + Vec2::new(-wd, 14.0), &t, 13.0, Color32::WHITE, with_alpha(Color32::BLACK, 150), false); }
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
                            ui.painter().circle_filled(Pos2::new(x + 5.0, by), 4.5, RED);
                            ui.painter().text(Pos2::new(x + 16.0, by), Align2::LEFT_CENTER, "LIVE", bold(13.0), Color32::WHITE);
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
                        if !w.vod && !fs {
                            let cr = Rect::from_center_size(Pos2::new(rx - 18.0, by), Vec2::splat(40.0));
                            if icon_btn(ui, cr, Icon::Chat, true, if self.chat_open { "채팅 접기" } else { "채팅 펴기" }).clicked() {
                                self.chat_open = !self.chat_open;
                            }
                            rx -= 46.0;
                        }
                        let hwr = Rect::from_min_size(Pos2::new(rx - 118.0, by - 14.0), Vec2::new(118.0, 28.0));
                        let hw_t = if self.hw_accel { "하드웨어 가속 켬" } else { "하드웨어 가속 끔" };
                        if chip_btn(ui, hwr, hw_t, if self.hw_accel { GREEN } else { Color32::WHITE }, with_alpha(Color32::BLACK, 120), 12.0, false).clicked() {
                            self.hw_accel = !self.hw_accel;
                            self.mark_dirty_flag = true;
                            restart = true;
                        }
                        rx -= 128.0;
                        let cr = Rect::from_min_size(Pos2::new(rx - 92.0, by - 16.0), Vec2::new(92.0, 32.0));
                        ui.scope_builder(egui::UiBuilder::new().max_rect(cr).layout(Layout::left_to_right(Align::Center)), |ui| {
                            if w.vod {
                                egui::ComboBox::from_id_salt("speed").width(70.0).selected_text(format!("{}x", st.speed)).show_ui(ui, |ui| {
                                    for sp in [0.5f32, 0.75, 1.0, 1.25, 1.5, 2.0] {
                                        if ui.selectable_label(false, format!("{sp}x")).clicked() {
                                            w.player.set_speed(sp);
                                        }
                                    }
                                });
                            } else {
                                egui::ComboBox::from_id_salt("quality").width(70.0).selected_text(st.quality.clone().unwrap_or_else(|| "자동".into())).show_ui(ui, |ui| {
                                    if ui.selectable_label(false, "자동(최고)").clicked() {
                                        w.player.set_quality(None);
                                    }
                                    for v in &st.variants {
                                        if ui.selectable_label(false, &v.name).clicked() {
                                            w.player.set_quality(Some(v.name.clone()));
                                        }
                                    }
                                });
                            }
                        });
                    }

                    if fs {
                        return;
                    }
                    // ---- info under the video ----
                    let (ir, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 126.0), Sense::hover());
                    let x = ir.left() + 24.0;
                    avatar(ui, Pos2::new(x + 30.0, ir.top() + 46.0), 60.0, w.avatar.as_deref(), &w.name);
                    let tx = x + 76.0;
                    let right_w = if w.vod { 0.0 } else { 150.0 };
                    let tw = ir.right() - tx - 24.0 - right_w;
                    fit_text(ui, Pos2::new(tx, ir.top() + 18.0), &w.title, bold(20.0), TEXT, tw);
                    let nr = fit_text(ui, Pos2::new(tx, ir.top() + 50.0), &w.name, bold(14.5), TEXT, tw.min(260.0));
                    if w.followers > 0 {
                        fit_text(ui, Pos2::new(nr.right() + 12.0, ir.top() + 52.0), &format!("팔로워 {}명", fmt_num(w.followers)), norm(13.0), SUB, 200.0);
                    }
                    let mut px = tx;
                    let py = ir.top() + 82.0;
                    if !w.category.is_empty() {
                        px += pill(ui, Pos2::new(px, py), &w.category, 12.0, GREEN, with_alpha(GREEN, 28), true) + 6.0;
                    }
                    for t in w.tags.iter().take(5) {
                        let wd = text_width(ui, t, norm(12.0)) + 12.0;
                        if px + wd > tx + tw {
                            break;
                        }
                        px += pill(ui, Pos2::new(px, py), t, 12.0, SUB, FIELD, false) + 6.0;
                    }
                    if !w.vod {
                        let rr = ir.right() - 24.0;
                        let vt = format!("{}명 시청 중", fmt_num(w.viewers));
                        ui.painter().text(Pos2::new(rr, ir.top() + 26.0), Align2::RIGHT_CENTER, &vt, bold(15.0), TEXT);
                        let tw2 = text_width(ui, &vt, bold(15.0));
                        ui.painter().circle_filled(Pos2::new(rr - tw2 - 12.0, ir.top() + 26.0), 4.5, RED);
                        if !self.chat_open {
                            let cr = Rect::from_min_size(Pos2::new(rr - 96.0, ir.top() + 54.0), Vec2::new(96.0, 30.0));
                            if chip_btn(ui, cr, "채팅 펴기", Color32::BLACK, GREEN, 13.0, true).clicked() {
                                self.chat_open = true;
                            }
                        }
                        if st.hw_active {
                            pill(ui, Pos2::new(rr - 40.0, ir.top() + 92.0), "GPU", 11.0, GREEN, with_alpha(GREEN, 28), true);
                        }
                    }
                    let (lr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                    ui.painter().rect_filled(lr, 0.0, LINE);
                });
        });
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
