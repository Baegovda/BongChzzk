//! Chat panel (right side of the watch page).
use super::theme::*;
use super::App;
use crate::chat::ChatEvent;
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Vec2};
use std::collections::HashMap;

impl App {
    pub(super) fn chat_panel(&mut self, ui_root: &mut egui::Ui) {
        let Some(w) = self.watch.as_mut() else { return };
        let logged = self.user.is_some();
        let chat_font = self.chat_font;
        let chat_open = &mut self.chat_open;
        let font_ref = &mut self.chat_font;
        // never let chat take more than 40% of the window
        let max_w = (ui_root.ctx().content_rect().width() * 0.4).clamp(260.0, 700.0);
        let resp = egui::Panel::right("chat")
            .resizable(true)
            .default_size(self.chat_width.min(max_w))
            .size_range(260.0..=max_w)
            .show_separator_line(true)
            .frame(egui::Frame::new().fill(PANEL))
            .show(ui_root, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                let (hr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 50.0), Sense::hover());
                ui.painter().text(hr.left_center() + Vec2::new(16.0, 0.0), Align2::LEFT_CENTER, "채팅", bold(16.0), TEXT);
                let cb = Rect::from_center_size(Pos2::new(hr.right() - 26.0, hr.center().y), Vec2::splat(34.0));
                if icon_btn(ui, cb, Icon::ChevRight, true, "채팅 접기").clicked() {
                    *chat_open = false;
                }
                let plus = Rect::from_center_size(Pos2::new(cb.left() - 22.0, hr.center().y), Vec2::new(34.0, 28.0));
                if chip_btn(ui, plus, "가+", SUB, FIELD, 12.0, false).on_hover_text("글씨 키우기").clicked() {
                    *font_ref = (*font_ref + 1.0).min(24.0);
                }
                let minus = Rect::from_center_size(Pos2::new(plus.left() - 22.0, hr.center().y), Vec2::new(34.0, 28.0));
                if chip_btn(ui, minus, "가-", SUB, FIELD, 12.0, false).on_hover_text("글씨 줄이기").clicked() {
                    *font_ref = (*font_ref - 1.0).max(10.0);
                }
                let (lr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                ui.painter().rect_filled(lr, 0.0, LINE);
                let h = (ui.available_height() - 78.0).max(40.0);
                egui::ScrollArea::vertical().max_height(h).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                    egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for l in &w.lines {
                            chat_line(ui, &l.ev, chat_font);
                        }
                    });
                });
                if !w.chat_err.is_empty() {
                    ui.label(egui::RichText::new(&w.chat_err).small().color(Color32::from_rgb(255, 120, 120)));
                }
                egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                    egui::Frame::new().fill(FIELD).corner_radius(20.0).inner_margin(egui::Margin::symmetric(14, 4)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let hint = if logged { "채팅을 입력해 주세요" } else { "로그인 후 채팅할 수 있어요" };
                            let r = ui.add(egui::TextEdit::singleline(&mut w.input).frame(egui::Frame::NONE).desired_width(ui.available_width() - 64.0).hint_text(egui::RichText::new(hint).color(DIM)).margin(egui::Margin::symmetric(0, 8)).vertical_align(egui::Align::Center));
                            let (br, _) = ui.allocate_exact_size(Vec2::new(54.0, 30.0), Sense::hover());
                            let send_click = chip_btn(ui, br, "전송", if w.input.trim().is_empty() { DIM } else { Color32::BLACK }, if w.input.trim().is_empty() { HOVER } else { GREEN }, 13.0, true).clicked();
                            let send = send_click || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                            if send && !w.input.trim().is_empty() {
                                if let Some(c) = &w.chat {
                                    w.chat_err = match c.send(w.input.trim()) {
                                        Ok(()) => String::new(),
                                        Err(e) => format!("채팅 보내기 실패: {e}"),
                                    };
                                }
                                w.input.clear();
                                r.request_focus();
                            }
                        });
                    });
                });
            });
        self.chat_width = resp.response.rect.width();
    }
}

fn chat_line(ui: &mut egui::Ui, ev: &ChatEvent, font: f32) {
    match ev {
        ChatEvent::Message { sender, text, emojis, .. } => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for b in &sender.badges {
                    ui.add(egui::Image::new(b.clone()).fit_to_exact_size(Vec2::splat(font + 2.0)));
                }
                let color = match sender.role.as_str() {
                    "streamer" => GOLD,
                    "streaming_chat_manager" => Color32::from_rgb(120, 220, 140),
                    _ => name_color(&sender.nickname, sender.nickname_color.as_deref()),
                };
                ui.label(egui::RichText::new(&sender.nickname).font(bold(font)).color(color));
                emote_text(ui, text, emojis, font, TEXT);
            });
            ui.add_space(3.0);
        }
        ChatEvent::Donation { sender, amount, text, anonymous, emojis, .. } => {
            let n = if *anonymous { "익명의 후원자" } else { sender.nickname.as_str() };
            egui::Frame::new().fill(Color32::from_rgb(0x2b, 0x24, 0x10)).stroke(egui::Stroke::new(1.0, with_alpha(GOLD, 120))).corner_radius(10.0).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("치즈 후원").font(bold(font - 1.0)).color(GOLD));
                    ui.label(egui::RichText::new(format!("{n}  {}치즈", fmt_num(*amount))).font(bold(font)).color(Color32::WHITE));
                });
                if !text.is_empty() {
                    ui.horizontal_wrapped(|ui| emote_text(ui, text, emojis, font, TEXT));
                }
            });
            ui.add_space(4.0);
        }
        ChatEvent::Subscription { nickname, months, .. } => {
            egui::Frame::new().fill(Color32::from_rgb(0x22, 0x1b, 0x33)).stroke(egui::Stroke::new(1.0, Color32::from_rgb(0x7a, 0x5a, 0xd0))).corner_radius(10.0).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new(format!("{nickname}님이 구독했어요 ({months}개월째)")).font(bold(font)).color(Color32::from_rgb(0xd0, 0xbc, 0xff)));
            });
            ui.add_space(4.0);
        }
        ChatEvent::Pin { text: Some(t), nickname } => {
            egui::Frame::new().fill(FIELD).corner_radius(10.0).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new(format!("고정 메시지 · {nickname}")).font(bold(font - 1.0)).color(GREEN));
                ui.label(egui::RichText::new(t).size(font).color(TEXT));
            });
            ui.add_space(4.0);
        }
        ChatEvent::Notice(t) => {
            ui.label(egui::RichText::new(t).size(font - 1.0).color(DIM));
        }
        ChatEvent::Error(e) => {
            ui.label(egui::RichText::new(e).size(font - 1.0).color(Color32::from_rgb(255, 120, 120)));
        }
        ChatEvent::Disconnected(e) => {
            ui.label(egui::RichText::new(format!("채팅 연결이 끊겼어요 ({e})")).size(font - 1.0).color(DIM));
        }
        _ => {}
    }
}

fn emote_text(ui: &mut egui::Ui, text: &str, emojis: &HashMap<String, String>, font: f32, col: Color32) {
    let mut rest = text;
    while let Some(s) = rest.find("{:") {
        if let Some(e) = rest[s..].find(":}") {
            let name = &rest[s + 2..s + e];
            if s > 0 {
                ui.label(egui::RichText::new(&rest[..s]).size(font).color(col));
            }
            match emojis.get(name) {
                Some(u) => {
                    ui.add(egui::Image::new(u.clone()).fit_to_exact_size(Vec2::splat(font * 1.8)));
                }
                None => {
                    ui.label(egui::RichText::new(format!("{{:{name}:}}")).size(font).color(col));
                }
            }
            rest = &rest[s + e + 2..];
        } else {
            break;
        }
    }
    if !rest.is_empty() {
        ui.label(egui::RichText::new(rest).size(font).color(col));
    }
}
