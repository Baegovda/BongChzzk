//! Settings screen (plain Korean). `show` returns true when something changed so the caller saves.
use crate::features::interest::{self, AddResult};
use crate::features::logs::ClaimStatus;
use crate::features::settings::{self, Settings};
use eframe::egui::{self, Color32, RichText};

pub struct SettingsCtx {
    /// Total gained so far (from the log history).
    pub log_total: u64,
    /// Current 통나무 amount if known.
    pub log_count_now: Option<u64>,
    /// Status line shown at the top (the screen also writes backup results here).
    pub toast: String,
    pub logged_in_name: Option<String>,
}

#[derive(Clone, Default)]
struct Local {
    add_input: String,
    add_name: String,
    msg: String,
}

fn check(ui: &mut egui::Ui, v: &mut bool, label: &str) -> bool {
    ui.checkbox(v, label).changed()
}

fn pick(ui: &mut egui::Ui, id: &str, label: &str, v: &mut u32, opts: &[u32], unit: &str) -> bool {
    let mut ch = false;
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(id).selected_text(format!("{}{}", *v, unit)).show_ui(ui, |ui| {
            for o in opts {
                ch |= ui.selectable_value(v, *o, format!("{o}{unit}")).changed();
            }
        });
    });
    ch
}

fn drag(ui: &mut egui::Ui, label: &str, v: &mut u32, r: std::ops::RangeInclusive<u32>, unit: &str) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::DragValue::new(v).range(r).suffix(unit)).changed()
    })
    .inner
}

fn fmt_num(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// ms since epoch -> "MM-DD HH:MM" (Korean time, UTC+9).
fn fmt_time(ms: u64) -> String {
    let secs = ms / 1000 + 9 * 3600;
    let days = (secs / 86400) as i64;
    let (h, m) = ((secs % 86400) / 3600, (secs % 3600) / 60);
    // civil from days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let _ = era;
    format!("{mo:02}-{d:02} {h:02}:{m:02}")
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn show(ui: &mut egui::Ui, s: &mut Settings, ctx: &mut SettingsCtx) -> bool {
    let id = ui.scope_id().with("settings_local");
    let mut loc: Local = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    let mut ch = false;

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        if !ctx.toast.is_empty() {
            ui.label(RichText::new(&ctx.toast).color(Color32::from_rgb(90, 170, 255)));
        }
        if !loc.msg.is_empty() {
            ui.label(RichText::new(&loc.msg).color(Color32::from_rgb(90, 170, 255)));
        }
        match &ctx.logged_in_name {
            Some(n) => ui.label(format!("로그인: {n}")),
            None => ui.label("로그인하지 않았어요"),
        };
        ui.add_space(4.0);

        egui::CollapsingHeader::new("윈도우").default_open(true).show(ui, |ui| {
            let mut auto = crate::install::autostart_enabled();
            if ui.checkbox(&mut auto, "윈도우를 켤 때 자동으로 시작 (작업 표시줄에 작게)").changed() {
                crate::install::set_autostart(auto);
            }
        });

        egui::CollapsingHeader::new("화면·재생").default_open(true).show(ui, |ui| {
            ch |= check(ui, &mut s.hw_accel, "하드웨어 가속 (끄면 CPU로 그려요)");
            ch |= check(ui, &mut s.auto_play, "자동 재생");
            ch |= check(ui, &mut s.auto_wide, "넓은 화면으로 보기");
            ch |= check(ui, &mut s.wide_fullscreen, "넓은 전체화면");
            ch |= check(ui, &mut s.arrow_seek, "방향키로 앞뒤 이동");
            if s.arrow_seek {
                ch |= pick(ui, "seek", "한 번에 이동", &mut s.seek_seconds, &[5, 10, 15, 30], "초");
            }
            ch |= check(ui, &mut s.vivid, "선명한 화면");
            ch |= check(ui, &mut s.lock_quality, "화질 고정");
            if s.lock_quality {
                ch |= pick(ui, "quality", "목표 화질", &mut s.target_quality, &[144, 270, 360, 480, 720, 1080], "p");
            }
            ch |= check(ui, &mut s.close_notices, "안내창 자동으로 닫기");
            ch |= check(ui, &mut s.hide_time_guide, "시간 안내 숨기기");
        });

        egui::CollapsingHeader::new("버퍼링 자동 복구").show(ui, |ui| {
            ch |= check(ui, &mut s.buffer_recovery, "켜기");
            ui.add_enabled_ui(s.buffer_recovery, |ui| {
                ch |= drag(ui, "끊김이 이만큼 이어지면 복구", &mut s.threshold_sec, 1..=60, "초");
                ch |= drag(ui, "복구 뒤 쉬는 시간", &mut s.cooldown_sec, 1..=120, "초");
                ch |= check(ui, &mut s.recovery_toast, "복구하면 알림 보여주기");
                ch |= check(ui, &mut s.retry_timer, "다시 시도 타이머 보여주기");
            });
        });

        egui::CollapsingHeader::new("채팅").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("글씨 크기");
                let mut custom = s.chat_font_size != 0;
                if ui.checkbox(&mut custom, "직접 정하기").changed() {
                    s.chat_font_size = if custom { 16 } else { 0 };
                    ch = true;
                }
                if custom {
                    ch |= ui.add(egui::Slider::new(&mut s.chat_font_size, 12..=28)).changed();
                } else {
                    ui.label("(기본)");
                }
            });
            ui.horizontal(|ui| {
                ui.label("시청자 수 보이는 곳");
                ch |= ui.checkbox(&mut s.viewer_overlay, "영상 위").changed();
                ch |= ui.checkbox(&mut s.viewer_chat, "채팅 제목 옆").changed();
            });
            ch |= check(ui, &mut s.hide_ranking, "주간 랭킹 가리기");
            ch |= check(ui, &mut s.blur_rank_names, "후원 랭킹 닉네임 흐리게");
        });

        egui::CollapsingHeader::new("통나무").show(ui, |ui| {
            ch |= check(ui, &mut s.auto_log_power, "통나무 자동 받기");
            ch |= check(ui, &mut s.log_power_count, "통나무 개수 보기");
            ui.label(format!("지금까지 받은 합계: {}개", fmt_num(ctx.log_total)));
            if let Some(n) = ctx.log_count_now {
                ui.label(format!("지금 가진 통나무: {}개", fmt_num(n)));
            }
            ui.add_space(4.0);
            ui.label(RichText::new("받은 기록 (최근 순)").strong());
            if s.log_history.is_empty() {
                ui.weak("아직 기록이 없어요");
            } else {
                egui::ScrollArea::vertical().id_salt("loghist").max_height(180.0).show(ui, |ui| {
                    egui::Grid::new("loggrid").striped(true).num_columns(4).show(ui, |ui| {
                        ui.label(RichText::new("시간").weak());
                        ui.label(RichText::new("스트리머").weak());
                        ui.label(RichText::new("받은 양").weak());
                        ui.label(RichText::new("상태").weak());
                        ui.end_row();
                        let mut rows: Vec<_> = s.log_history.iter().collect();
                        rows.sort_by(|a, b| b.at_ms.cmp(&a.at_ms));
                        for e in rows {
                            ui.label(fmt_time(e.at_ms));
                            let name = if e.name.is_empty() { &e.channel } else { &e.name };
                            ui.label(name.chars().take(20).collect::<String>());
                            let amt = e.gained.or(e.reward).map(|n| format!("+{}", fmt_num(n))).unwrap_or_else(|| "-".into());
                            ui.label(amt);
                            let (t, c) = match e.status {
                                ClaimStatus::Ok => ("받았어요", Color32::from_rgb(90, 200, 120)),
                                ClaimStatus::Pending => ("받는 중", Color32::from_rgb(230, 190, 70)),
                                ClaimStatus::Unknown => ("확인 못 했어요", Color32::from_rgb(230, 190, 70)),
                                ClaimStatus::Failed => ("실패", Color32::from_rgb(230, 90, 90)),
                            };
                            ui.label(RichText::new(t).color(c));
                            ui.end_row();
                        }
                    });
                });
            }
        });

        egui::CollapsingHeader::new("팔로잉").show(ui, |ui| {
            ch |= check(ui, &mut s.follow_refresh, "자동 새로고침");
            if s.follow_refresh {
                ch |= pick(ui, "fol", "새로고침 간격", &mut s.follow_interval, &[5, 10, 30, 60], "초");
            }
        });

        egui::CollapsingHeader::new("관심 스트리머").show(ui, |ui| {
            ch |= check(ui, &mut s.watch_enabled, "켜기 (방송을 켜면 자동으로 알려요)");
            ch |= check(ui, &mut s.notify_interest, "방송 시작 알림");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut loc.add_input).hint_text("채널 주소 또는 ID").desired_width(220.0));
                ui.add(egui::TextEdit::singleline(&mut loc.add_name).hint_text("이름 (안 써도 돼요)").desired_width(120.0));
                if ui.button("추가").clicked() {
                    loc.msg = match interest::add(&mut s.interest, &loc.add_input, &loc.add_name) {
                        AddResult::Added(_) => {
                            ch = true;
                            loc.add_input.clear();
                            loc.add_name.clear();
                            "추가했어요".into()
                        }
                        AddResult::Duplicate(_) => "이미 있는 스트리머예요".into(),
                        AddResult::Invalid => "주소나 ID를 알아볼 수 없어요".into(),
                    };
                }
            });
            if s.interest.is_empty() {
                ui.weak("등록한 스트리머가 없어요");
            }
            let n = s.interest.len();
            let mut act: Option<(usize, usize)> = None;
            let mut del: Option<String> = None;
            for i in 0..n {
                ui.horizontal(|ui| {
                    ui.label(format!("{}.", i + 1));
                    let e = &mut s.interest[i];
                    if ui.add(egui::TextEdit::singleline(&mut e.name).hint_text("이름").desired_width(130.0)).changed() {
                        ch = true;
                    }
                    ui.weak(&e.channel_id[..8]);
                    if ui.add_enabled(i > 0, egui::Button::new("위로")).clicked() {
                        act = Some((i, i - 1));
                    }
                    if ui.add_enabled(i + 1 < n, egui::Button::new("아래로")).clicked() {
                        act = Some((i, i + 1));
                    }
                    if ui.button("삭제").clicked() {
                        del = Some(e.channel_id.clone());
                    }
                });
            }
            if let Some((a, b)) = act {
                ch |= interest::move_to(&mut s.interest, a, b);
            }
            if let Some(d) = del {
                ch |= interest::remove(&mut s.interest, &d);
            }
        });

        egui::CollapsingHeader::new("설정 백업·복원").show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("파일로 저장").clicked() {
                    if let Some(p) = rfd::FileDialog::new().set_file_name("bongchzzk-backup.json").add_filter("백업 파일", &["json"]).save_file() {
                        let text = settings::export_backup(s, now_ms());
                        loc.msg = match std::fs::write(&p, text) {
                            Ok(_) => "백업 파일을 저장했어요".into(),
                            Err(e) => format!("저장하지 못했어요: {e}"),
                        };
                    }
                }
                if ui.button("파일에서 불러오기").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("백업 파일", &["json"]).pick_file() {
                        loc.msg = match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| settings::import_backup(&t)) {
                            Ok(new) => {
                                *s = new;
                                ch = true;
                                "설정을 불러왔어요".into()
                            }
                            Err(e) => format!("불러오지 못했어요: {e}"),
                        };
                    }
                }
            });
            ui.weak("설정, 관심 스트리머, 통나무 기록이 들어 있어요. 로그인 정보는 건드리지 않아요.");
        });
    });

    if ch {
        s.normalize();
    }
    ui.data_mut(|d| d.insert_temp(id, loc));
    ch
}
