//! egui screens (lead). Network work runs in threads and reports through `Msg`.
use crate::api::{self, Category, Clip, FollowingItem, LiveSummary, Video};
use crate::features::buffer_recovery as br;
use crate::chat::{ChatAuth, ChatClient, ChatEvent};
use crate::features::{self, logs, settings::Settings};
mod settings_view;
use crate::login;
use crate::tray::{Tray, TrayEvent};
use crate::watcher::{LiveStarted, Watcher};
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use crate::player::{Player, PlayerState};
use eframe::egui::{self, Color32, RichText};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Following,
    Main,
    Recommended,
    Categories,
    Vod,
    Clips,
    Settings,
}

enum Msg {
    Following(Result<Vec<FollowingItem>, String>),
    Main(Result<Vec<LiveSummary>, String>),
    Recommended(Result<Vec<LiveSummary>, String>),
    Categories(Result<Vec<Category>, String>),
    CategoryLives(Result<Vec<LiveSummary>, String>),
    User(Result<api::UserStatus, String>),
    Vods(Result<Vec<Video>, String>),
    Clips(Result<Vec<Clip>, String>),
    VodPlayback { key: String, res: Result<String, String> },
    Viewers { channel_id: String, count: i64 },
    Log { amount: u64, entries: Vec<logs::LogEntry> },
    Playback { channel_id: String, res: Result<(String, String), String> },
}

enum Load<T> {
    None,
    Loading,
    Done(T),
    Failed(String),
}
impl<T> Load<T> {
    fn from(r: Result<T, String>) -> Self {
        match r {
            Ok(v) => Load::Done(v),
            Err(e) => Load::Failed(e),
        }
    }
}

struct ChatLine {
    ev: ChatEvent,
}

struct Watch {
    channel_id: String,
    name: String,
    title: String,
    viewers: i64,
    player: Player,
    chat: Option<ChatClient>,
    chat_rx: Option<Receiver<ChatEvent>>,
    lines: Vec<ChatLine>,
    input: String,
    status_line: String,
    chat_err: String,
    quality_applied: bool,
    vod: bool,
    master_url: String,
    volume: f32,
    recovery: br::Recovery,
    reco_msg: Option<String>,
    started: std::time::Instant,
}

pub struct App {
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    client: Arc<api::Client>,
    tab: Tab,
    following: Load<Vec<FollowingItem>>,
    main: Load<Vec<LiveSummary>>,
    recommended: Load<Vec<LiveSummary>>,
    categories: Load<Vec<Category>>,
    cat_lives: Load<Vec<LiveSummary>>,
    cat_open: Option<Category>,
    vods: Load<Vec<Video>>,
    clips: Load<Vec<Clip>>,
    watch: Option<Watch>,
    hw_accel: bool,
    chat_open: bool,
    chat_width: f32,
    chat_font: f32,
    login: Arc<login::Store>,
    login_gen: u64,
    user: Option<String>,
    settings: Settings,
    settings_dirty: Option<std::time::Instant>,
    tray: Option<Tray>,
    tray_rx: Receiver<TrayEvent>,
    watcher: Watcher,
    live_rx: Receiver<LiveStarted>,
    interest_ids: Arc<Mutex<Vec<String>>>,
    toast_rx: Receiver<String>,
    quitting: bool,
    last_viewer_poll: std::time::Instant,
    log_target: Arc<Mutex<Option<(String, String)>>>,
    log_auto: Arc<std::sync::atomic::AtomicBool>,
    log_amount: Option<u64>,
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, path) in [("malgun", "C:\\Windows\\Fonts\\malgun.ttf")] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
            for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts.families.entry(fam).or_default().insert(0, name.into());
            }
        }
    }
    ctx.set_fonts(fonts);
}

fn fmt_dur(sec: i64) -> String {
    let (h, m, s) = (sec / 3600, sec / 60 % 60, sec % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

fn fmt_num(n: i64) -> String {
    if n >= 10000 {
        format!("{:.1}만", n as f64 / 10000.0)
    } else {
        n.to_string()
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_fonts(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let (tx, rx) = channel();
        let settings = features::settings::load();
        let interest_ids = Arc::new(Mutex::new(settings.interest.iter().map(|i| i.channel_id.clone()).collect::<Vec<_>>()));
        let client0 = Arc::new(api::Client::new(None));
        let (tray, tray_rx) = Tray::start(cc.egui_ctx.clone());
        let (watcher, live_rx) = Watcher::start(client0, interest_ids.clone(), cc.egui_ctx.clone());
        let (toast_tx, toast_rx) = channel();
        crate::notify::set_click_sender(toast_tx);
        let log_target: Arc<Mutex<Option<(String, String)>>> = Arc::new(Mutex::new(None));
        let log_auto = Arc::new(std::sync::atomic::AtomicBool::new(settings.auto_log_power));
        let login0 = login::start(cc.egui_ctx.clone());
        start_log_worker(login0.clone(), log_target.clone(), log_auto.clone(), settings.log_history.clone(), tx.clone(), cc.egui_ctx.clone());
        let mut app = App {
            tx,
            rx,
            client: Arc::new(api::Client::new(None)),
            tab: Tab::Following,
            following: Load::None,
            main: Load::None,
            recommended: Load::None,
            categories: Load::None,
            cat_lives: Load::None,
            cat_open: None,
            vods: Load::None,
            clips: Load::None,
            watch: None,
            hw_accel: settings.hw_accel,
            chat_open: true,
            chat_width: settings.chat_panel_width,
            chat_font: if settings.chat_font_size == 0 { 14.0 } else { settings.chat_font_size as f32 },
            login: login0,
            login_gen: 0,
            user: None,
            settings,
            settings_dirty: None,
            tray: Some(tray),
            tray_rx,
            watcher,
            live_rx,
            interest_ids,
            toast_rx,
            quitting: false,
            last_viewer_poll: std::time::Instant::now(),
            log_target,
            log_auto,
            log_amount: None,
        };
        app.apply_login(&cc.egui_ctx, false);
        app.load_tab(&cc.egui_ctx);
        let a: Vec<String> = std::env::args().collect();
        if let Some(i) = a.iter().position(|x| x == "--vod") {
            if let Some(id) = a.get(i + 1) {
                app.start_vod(&cc.egui_ctx, format!("vod:{id}"), "시험".into(), "".into(), false);
            }
        }
        if let Some(i) = a.iter().position(|x| x == "--clip") {
            if let Some(id) = a.get(i + 1) {
                app.start_vod(&cc.egui_ctx, format!("clip:{id}"), "시험".into(), "".into(), true);
            }
        }
        if let Some(i) = a.iter().position(|x| x == "--watch") {
            if let Some(id) = a.get(i + 1) {
                app.start_watch(&cc.egui_ctx, id, "", "", 0);
            }
        }
        app
    }

    fn auth(&self) -> Option<ChatAuth> {
        self.login.cookies.lock().unwrap().as_ref().map(|c| ChatAuth { nid_aut: c.nid_aut.clone(), nid_ses: c.nid_ses.clone() })
    }

    /// Pick up new login cookies (from BongExtend or login.json).
    fn apply_login(&mut self, ctx: &egui::Context, reload: bool) {
        let g = self.login.generation.load(Ordering::SeqCst);
        if g == self.login_gen {
            return;
        }
        self.login_gen = g;
        let c = self.login.cookies.lock().unwrap().clone();
        let Some(c) = c else { return };
        self.client = Arc::new(api::Client::with_nid(&c.nid_aut, &c.nid_ses));
        self.watcher.set_client(self.client.clone());
        self.spawn(ctx, |cl, tx| {
            let _ = tx.send(Msg::User(cl.user_status().map_err(|e| e.to_string())));
        });
        if reload && self.watch.is_none() {
            self.load_tab(ctx);
        }
    }

    fn spawn<F: FnOnce(Arc<api::Client>, Sender<Msg>) + Send + 'static>(&self, ctx: &egui::Context, f: F) {
        let (c, tx, ctx) = (self.client.clone(), self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            f(c, tx);
            ctx.request_repaint();
        });
    }

    fn load_tab(&mut self, ctx: &egui::Context) {
        match self.tab {
            Tab::Following => {
                self.following = Load::Loading;
                self.spawn(ctx, |c, tx| {
                    let r = c.following_lives().map(|l| l.following_list.into_iter().filter(|f| f.is_live()).collect()).map_err(|e| {
                        if e.needs_login() { "login".to_string() } else { e.to_string() }
                    });
                    let _ = tx.send(Msg::Following(r));
                });
            }
            Tab::Main => {
                self.main = Load::Loading;
                self.spawn(ctx, |c, tx| {
                    let r = c.lives(48, &Vec::new()).map(|p| p.data).map_err(|e| e.to_string());
                    let _ = tx.send(Msg::Main(r));
                });
            }
            Tab::Recommended => {
                self.recommended = Load::Loading;
                self.spawn(ctx, |c, tx| {
                    let r = c
                        .home_recommended()
                        .map(|h| {
                            let mut v = h.top_recommended_lives;
                            for g in h.recommended_contents {
                                v.extend(g.lives);
                            }
                            v
                        })
                        .map_err(|e| e.to_string());
                    let _ = tx.send(Msg::Recommended(r));
                });
            }
            Tab::Settings => {}
            Tab::Vod => {
                self.vods = Load::Loading;
                self.spawn(ctx, |c, tx| {
                    let _ = tx.send(Msg::Vods(c.recommended_videos(48, &Vec::new()).map(|p| p.data).map_err(|e| e.to_string())));
                });
            }
            Tab::Clips => {
                self.clips = Load::Loading;
                self.spawn(ctx, |c, tx| {
                    let r = c
                        .home_recommended()
                        .map(|h| h.recommended_contents.into_iter().flat_map(|g| g.clips).collect::<Vec<_>>())
                        .map_err(|e| e.to_string());
                    let _ = tx.send(Msg::Clips(r));
                });
            }
            Tab::Categories => {
                self.categories = Load::Loading;
                self.spawn(ctx, |c, tx| {
                    let r = c.categories(60, &Vec::new()).map(|p| p.data).map_err(|e| e.to_string());
                    let _ = tx.send(Msg::Categories(r));
                });
            }
        }
    }

    fn open_category(&mut self, ctx: &egui::Context, cat: Category) {
        self.cat_lives = Load::Loading;
        let (t, i) = (cat.category_type.clone(), cat.category_id.clone());
        self.cat_open = Some(cat);
        self.spawn(ctx, move |c, tx| {
            let r = c.category_lives(&t, &i, 48, &Vec::new()).map(|p| p.data).map_err(|e| e.to_string());
            let _ = tx.send(Msg::CategoryLives(r));
        });
    }

    fn start_watch(&mut self, ctx: &egui::Context, channel_id: &str, name: &str, title: &str, viewers: i64) {
        if channel_id.is_empty() {
            return;
        }
        if let Some(old) = self.watch.take() {
            old.player.stop();
            if let Some(c) = &old.chat {
                c.close();
            }
        }
        *self.log_target.lock().unwrap() = Some((channel_id.to_string(), name.to_string()));
        self.log_amount = None;
        let player = Player::new(self.hw_accel);
        self.watch = Some(Watch {
            channel_id: channel_id.into(),
            name: name.into(),
            title: title.into(),
            viewers,
            player,
            chat: None,
            chat_rx: None,
            lines: vec![],
            input: String::new(),
            status_line: "불러오는 중…".into(),
            chat_err: String::new(),
            quality_applied: false,
            vod: false,
            master_url: String::new(),
            volume: 1.0,
            recovery: br::Recovery::new(self.settings.buffer_config()),
            reco_msg: None,
            started: std::time::Instant::now(),
        });
        let id = channel_id.to_string();
        self.spawn(ctx, move |c, tx| {
            let res = c
                .live_playback(&id)
                .map(|(d, p)| (p.master_url, d.chat_channel_id.unwrap_or_default()))
                .map_err(|e| e.to_string());
            let _ = tx.send(Msg::Playback { channel_id: id, res });
        });
    }

    fn start_vod(&mut self, ctx: &egui::Context, key: String, title: String, name: String, clip: bool) {
        self.stop_watch();
        let player = Player::new(self.hw_accel);
        self.watch = Some(Watch {
            channel_id: key.clone(),
            name,
            title,
            viewers: 0,
            player,
            chat: None,
            chat_rx: None,
            lines: vec![],
            input: String::new(),
            status_line: "불러오는 중…".into(),
            chat_err: String::new(),
            quality_applied: true,
            vod: true,
            master_url: String::new(),
            volume: 1.0,
            recovery: br::Recovery::new(self.settings.buffer_config()),
            reco_msg: None,
            started: std::time::Instant::now(),
        });
        let max_h = self.settings.target_quality as i64;
        let id = key.clone();
        self.spawn(ctx, move |c, tx| {
            let res = if clip {
                c.clip_playback(id.trim_start_matches("clip:")).map(|x| x.1)
            } else {
                c.video_playback(id.trim_start_matches("vod:").parse().unwrap_or(0)).map(|x| x.1)
            }
            .map_err(|e| e.to_string())
            .and_then(|v| v.progressive_for(max_h.max(1080)).map(|p| p.url.clone()).ok_or_else(|| "영상 주소가 없어요(성인·멤버 전용일 수 있어요)".to_string()));
            let _ = tx.send(Msg::VodPlayback { key: id, res });
        });
    }

    fn stop_watch(&mut self) {
        *self.log_target.lock().unwrap() = None;
        if let Some(w) = self.watch.take() {
            w.player.stop();
            if let Some(c) = &w.chat {
                c.close();
            }
        }
    }

    fn pump(&mut self, ctx: &egui::Context) {
        self.apply_login(ctx, true);
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::User(r) => match r {
                    Ok(u) if u.logged_in => self.user = Some(u.nickname.unwrap_or_else(|| "로그인됨".into())),
                    _ => {
                        self.user = None;
                    }
                },
                Msg::Vods(r) => self.vods = Load::from(r),
                Msg::Clips(r) => self.clips = Load::from(r),
                Msg::VodPlayback { key, res } => {
                    if let Some(w) = self.watch.as_mut().filter(|w| w.channel_id == key) {
                        match res {
                            Ok(url) => {
                                w.player.set_volume(w.volume);
                                w.player.play_mp4(url, 0.0);
                                w.status_line.clear();
                            }
                            Err(e) => w.status_line = format!("재생할 수 없어요: {e}"),
                        }
                    }
                }
                Msg::Viewers { channel_id, count } => {
                    if let Some(w) = self.watch.as_mut().filter(|w| w.channel_id == channel_id) {
                        w.viewers = count;
                    }
                }
                Msg::Log { amount, entries } => {
                    self.log_amount = Some(amount);
                    if entries != self.settings.log_history {
                        self.settings.log_history = entries;
                        self.mark_dirty();
                    }
                }
                Msg::Following(r) => self.following = Load::from(r),
                Msg::Main(r) => self.main = Load::from(r),
                Msg::Recommended(r) => self.recommended = Load::from(r),
                Msg::Categories(r) => self.categories = Load::from(r),
                Msg::CategoryLives(r) => self.cat_lives = Load::from(r),
                Msg::Playback { channel_id, res } => {
                    let auth = self.auth();
                    if let Some(w) = self.watch.as_mut().filter(|w| w.channel_id == channel_id) {
                        match res {
                            Ok((url, chat_id)) => {
                                w.master_url = url.clone();
                                w.player.set_volume(w.volume);
                                w.player.play_hls(url);
                                w.status_line.clear();
                                if !chat_id.is_empty() {
                                    let c = ChatClient::connect(chat_id, auth.clone());
                                    w.chat_rx = Some(c.events());
                                    w.chat = Some(c);
                                }
                            }
                            Err(e) => w.status_line = format!("방송을 열 수 없어요: {e}"),
                        }
                    }
                }
            }
        }
        self.handle_events(ctx);
        if let Some(w) = self.watch.as_mut() {
            if let Some(rx) = &w.chat_rx {
                while let Ok(ev) = rx.try_recv() {
                    w.lines.push(ChatLine { ev });
                }
                if w.lines.len() > 600 {
                    w.lines.drain(..w.lines.len() - 500);
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
    }

    fn mark_dirty(&mut self) {
        self.settings_dirty.get_or_insert_with(std::time::Instant::now);
    }

    fn save_settings_if_due(&mut self) {
        if let Some(t) = self.settings_dirty {
            if t.elapsed() > std::time::Duration::from_secs(2) {
                self.settings.hw_accel = self.hw_accel;
                self.settings.chat_panel_width = self.chat_width;
                let _ = features::settings::save(&self.settings);
                self.settings_dirty = None;
            }
        }
    }

    fn show_window(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn handle_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.tray_rx.try_recv() {
            match ev {
                TrayEvent::Show => self.show_window(ctx),
                TrayEvent::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        // interest list -> watcher
        {
            let ids: Vec<String> = self.settings.interest.iter().map(|i| i.channel_id.clone()).collect();
            let mut g = self.interest_ids.lock().unwrap();
            if *g != ids {
                *g = ids;
            }
        }
        while let Ok(ev) = self.live_rx.try_recv() {
            if !self.settings.watch_enabled {
                continue;
            }
            if self.settings.notify_interest {
                crate::notify::toast(&format!("{} 방송 시작", ev.name), &ev.title, Some(ev.channel_id.clone()));
            }
            if self.watch.as_ref().map(|w| w.channel_id != ev.channel_id).unwrap_or(true) {
                self.start_watch(ctx, &ev.channel_id, &ev.name, &ev.title, 0);
            }
        }
        while let Ok(id) = self.toast_rx.try_recv() {
            self.show_window(ctx);
            if self.watch.as_ref().map(|w| w.channel_id != id).unwrap_or(true) {
                self.start_watch(ctx, &id, "", "", 0);
            }
        }
        // viewer count every 30 s
        if let Some(w) = &self.watch {
            if self.last_viewer_poll.elapsed() > std::time::Duration::from_secs(30) {
                self.last_viewer_poll = std::time::Instant::now();
                let id = w.channel_id.clone();
                self.spawn(ctx, move |c, tx| {
                    if let Ok(st) = c.live_status(&id) {
                        let _ = tx.send(Msg::Viewers { channel_id: id, count: st.concurrent_user_count });
                    }
                });
            }
        }
        self.log_auto.store(self.settings.auto_log_power, Ordering::Relaxed);
        self.save_settings_if_due();
    }

    fn media_grid(&mut self, ui: &mut egui::Ui, items: &[(String, String, String, String, String)], clip: bool) {
        let mut pick = None;
        let card_w = 250.0;
        let cols = ((ui.available_width() / (card_w + 10.0)).floor() as usize).max(1);
        egui::Grid::new(ui.next_auto_id()).spacing([10.0, 14.0]).show(ui, |ui| {
            for (i, (key, title, thumb, name, dur)) in items.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.set_width(card_w);
                    let size = egui::vec2(card_w, card_w * 9.0 / 16.0);
                    if !thumb.is_empty() {
                        let r = ui.add(egui::Image::new(thumb.clone()).fit_to_exact_size(size).corner_radius(6.0).sense(egui::Sense::click()));
                        if r.clicked() {
                            pick = Some((key.clone(), title.clone(), name.clone()));
                        }
                        ui.painter().text(r.rect.right_bottom() - egui::vec2(6.0, 6.0), egui::Align2::RIGHT_BOTTOM, dur, egui::FontId::proportional(12.0), Color32::WHITE);
                    }
                    if ui.add(egui::Label::new(RichText::new(title).strong()).truncate().sense(egui::Sense::click())).clicked() {
                        pick = Some((key.clone(), title.clone(), name.clone()));
                    }
                    ui.add(egui::Label::new(RichText::new(name).small().weak()).truncate());
                });
                if (i + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });
        if let Some((k, t, n)) = pick {
            self.start_vod(ui.ctx(), k, t, n, clip);
        }
    }

    fn live_grid(&mut self, ui: &mut egui::Ui, lives: &[LiveSummary]) {
        let mut pick: Option<(String, String, String, i64)> = None;
        let card_w = 250.0;
        let cols = ((ui.available_width() / (card_w + 10.0)).floor() as usize).max(1);
        egui::Grid::new(ui.next_auto_id()).spacing([10.0, 14.0]).show(ui, |ui| {
            for (i, l) in lives.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.set_width(card_w);
                    let size = egui::vec2(card_w, card_w * 9.0 / 16.0);
                    if let Some(u) = l.thumbnail(480) {
                        let r = ui.add(egui::Image::new(u).fit_to_exact_size(size).corner_radius(6.0).sense(egui::Sense::click()));
                        if r.clicked() {
                            pick = Some(live_pick(l));
                        }
                        ui.painter().text(
                            r.rect.right_bottom() - egui::vec2(6.0, 6.0),
                            egui::Align2::RIGHT_BOTTOM,
                            format!("시청 {}", fmt_num(l.concurrent_user_count)),
                            egui::FontId::proportional(12.0),
                            Color32::WHITE,
                        );
                    }
                    let title = ui.add(egui::Label::new(RichText::new(&l.live_title).strong()).truncate().sense(egui::Sense::click()));
                    if title.clicked() {
                        pick = Some(live_pick(l));
                    }
                    let name = l.channel.as_ref().map(|c| c.channel_name.as_str()).unwrap_or("");
                    let cat = l.live_category_value.as_deref().unwrap_or("");
                    ui.add(egui::Label::new(RichText::new(format!("{name}  ·  {cat}")).small().weak()).truncate());
                });
                if (i + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });
        if let Some((id, name, title, v)) = pick {
            self.start_watch(ui.ctx(), &id, &name, &title, v);
        }
    }

    fn list_screen<T>(&mut self, ui: &mut egui::Ui, load: &Load<T>, empty: &str) -> bool {
        match load {
            Load::None | Load::Loading => {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    ui.spinner();
                    ui.label("불러오는 중…");
                });
                false
            }
            Load::Failed(e) => {
                ui.add_space(30.0);
                ui.label(RichText::new(format!("불러오지 못했어요: {e}")).color(Color32::LIGHT_RED));
                false
            }
            Load::Done(_) => {
                let _ = empty;
                true
            }
        }
    }

    fn home_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (t, n) in [(Tab::Following, "팔로우"), (Tab::Main, "메인"), (Tab::Recommended, "추천"), (Tab::Categories, "카테고리"), (Tab::Vod, "다시보기"), (Tab::Clips, "클립"), (Tab::Settings, "설정")] {
                if ui.selectable_label(self.tab == t, RichText::new(n).size(16.0)).clicked() {
                    self.tab = t;
                    self.cat_open = None;
                    self.load_tab(ui.ctx());
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match &self.user {
                Some(n) => ui.label(RichText::new(format!("내 계정: {n}")).color(Color32::LIGHT_GREEN)),
                None => ui.label(RichText::new("내 계정: 로그인 안 됨").weak()),
            });
            if ui.button("새로고침").clicked() {
                if self.tab == Tab::Categories {
                    self.cat_open = None;
                }
                self.load_tab(ui.ctx());
            }
            if self.watch.is_some() && ui.button("◀ 방송으로 돌아가기").clicked() {
                // handled by `show_home` flag
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
            Tab::Following => {
                let l = std::mem::replace(&mut self.following, Load::None);
                if let Load::Failed(e) = &l {
                    if e == "login" {
                        ui.add_space(20.0);
                        ui.label(RichText::new("로그인이 필요해요").size(18.0));
                        ui.label("브라우저에서 BongExtend가 로그인 정보를 넘겨주면 팔로우 목록이 보여요. (준비 중)");
                        self.following = l;
                        return;
                    }
                }
                if self.list_screen(ui, &l, "") {
                    if let Load::Done(items) = &l {
                        let lives: Vec<LiveSummary> = items
                            .iter()
                            .map(|f| {
                                let mut s = f.live_info.clone().unwrap_or_default();
                                if s.channel.is_none() {
                                    s.channel = f.channel.clone();
                                }
                                if s.channel_id.is_none() {
                                    s.channel_id = Some(f.channel_id.clone());
                                }
                                s
                            })
                            .collect();
                        if lives.is_empty() {
                            ui.label("지금 방송 중인 팔로우가 없어요.");
                        } else {
                            self.live_grid(ui, &lives);
                        }
                    }
                }
                self.following = l;
            }
            Tab::Main => {
                let l = std::mem::replace(&mut self.main, Load::None);
                if self.list_screen(ui, &l, "") {
                    if let Load::Done(v) = &l {
                        self.live_grid(ui, v);
                    }
                }
                self.main = l;
            }
            Tab::Recommended => {
                let l = std::mem::replace(&mut self.recommended, Load::None);
                if self.list_screen(ui, &l, "") {
                    if let Load::Done(v) = &l {
                        self.live_grid(ui, v);
                    }
                }
                self.recommended = l;
            }
            Tab::Vod => {
                let l = std::mem::replace(&mut self.vods, Load::None);
                if self.list_screen(ui, &l, "") {
                    if let Load::Done(v) = &l {
                        let items: Vec<(String, String, String, String, String)> = v
                            .iter()
                            .map(|x| (format!("vod:{}", x.video_no), x.video_title.clone(), x.thumbnail_image_url.clone().unwrap_or_default(), x.channel.as_ref().map(|c| c.channel_name.clone()).unwrap_or_default(), fmt_dur(x.duration)))
                            .collect();
                        self.media_grid(ui, &items, false);
                    }
                }
                self.vods = l;
            }
            Tab::Clips => {
                let l = std::mem::replace(&mut self.clips, Load::None);
                if self.list_screen(ui, &l, "") {
                    if let Load::Done(v) = &l {
                        let items: Vec<(String, String, String, String, String)> = v
                            .iter()
                            .map(|x| (format!("clip:{}", x.clip_uid), x.clip_title.clone(), x.thumbnail_image_url.clone().unwrap_or_default(), x.owner_channel.as_ref().map(|c| c.channel_name.clone()).unwrap_or_default(), fmt_dur(x.duration)))
                            .collect();
                        self.media_grid(ui, &items, true);
                    }
                }
                self.clips = l;
            }
            Tab::Settings => {
                let total: u64 = self.settings.log_history.iter().filter_map(|e| e.gained).sum();
                let mut cx = settings_view::SettingsCtx { log_total: total, log_count_now: self.log_amount, toast: String::new(), logged_in_name: self.user.clone() };
                if settings_view::show(ui, &mut self.settings, &mut cx) {
                    self.hw_accel = self.settings.hw_accel;
                    self.chat_font = if self.settings.chat_font_size == 0 { 14.0 } else { self.settings.chat_font_size as f32 };
                    self.mark_dirty();
                }
            }
            Tab::Categories => {
                if let Some(cat) = self.cat_open.clone() {
                    if ui.button("◀ 카테고리 목록").clicked() {
                        self.cat_open = None;
                        return;
                    }
                    ui.heading(&cat.category_value);
                    let l = std::mem::replace(&mut self.cat_lives, Load::None);
                    if self.list_screen(ui, &l, "") {
                        if let Load::Done(v) = &l {
                            self.live_grid(ui, v);
                        }
                    }
                    self.cat_lives = l;
                } else {
                    let l = std::mem::replace(&mut self.categories, Load::None);
                    if self.list_screen(ui, &l, "") {
                        if let Load::Done(cats) = &l {
                            let mut pick = None;
                            ui.horizontal_wrapped(|ui| {
                                for c in cats {
                                    ui.vertical(|ui| {
                                        ui.set_width(130.0);
                                        if let Some(u) = &c.poster_image_url {
                                            let r = ui.add(egui::Image::new(u.clone()).fit_to_exact_size(egui::vec2(130.0, 173.0)).corner_radius(6.0).sense(egui::Sense::click()));
                                            if r.clicked() {
                                                pick = Some(c.clone());
                                            }
                                        }
                                        ui.add(egui::Label::new(RichText::new(&c.category_value).strong()).truncate());
                                        ui.label(RichText::new(format!("시청 {}", fmt_num(c.concurrent_user_count))).small().weak());
                                    });
                                }
                            });
                            if let Some(c) = pick {
                                self.categories = l;
                                self.open_category(ui.ctx(), c);
                                return;
                            }
                        }
                    }
                    self.categories = l;
                }
            }
        });
    }

    fn watch_ui(&mut self, ui_root: &mut egui::Ui) {
        let ctx = ui_root.ctx().clone();
        let ctx = &ctx;
        let Some(w) = self.watch.as_mut() else { return };
        let mut back = false;
        let mut toggle_hw = false;
        let mut rebuild = false;
        egui::Panel::top("watch_top").show(ui_root, |ui| {
            ui.horizontal(|ui| {
                if ui.button("◀ 목록").clicked() {
                    back = true;
                }
                ui.label(RichText::new(&w.name).strong());
                ui.add(egui::Label::new(RichText::new(&w.title).weak()).truncate());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !w.vod && ui.selectable_label(self.chat_open, "채팅").clicked() {
                        self.chat_open = !self.chat_open;
                    }
                    let st = w.player.status();
                    if ui.checkbox(&mut self.hw_accel, "하드웨어 가속").changed() {
                        toggle_hw = true;
                    }
                    if ui.add(egui::Slider::new(&mut w.volume, 0.0..=1.0).show_value(false).text("소리")).changed() {
                        w.player.set_volume(w.volume);
                    }
                    if !w.vod {
                    egui::ComboBox::from_id_salt("quality")
                        .selected_text(st.quality.clone().unwrap_or_else(|| "자동".into()))
                        .show_ui(ui, |ui| {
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
                    if !w.vod && self.settings.viewer_chat {
                        ui.label(RichText::new(format!("시청 {}", fmt_num(w.viewers))).weak());
                    }
                    if self.settings.log_power_count {
                        if let Some(a) = self.log_amount {
                            ui.label(RichText::new(format!("통나무 {a}")).weak());
                        }
                    }
                    if st.hw_active {
                        ui.label(RichText::new("GPU").small().color(Color32::LIGHT_GREEN));
                    }
                });
            });
        });
        if w.vod {
            egui::Panel::bottom("vod_bar").show(ui_root, |ui| {
                let st = w.player.status();
                ui.horizontal(|ui| {
                    let paused = w.player.is_paused();
                    if ui.button(if paused { "재생" } else { "멈춤" }).clicked() {
                        w.player.set_paused(!paused);
                    }
                    ui.label(fmt_dur(st.position as i64));
                    let mut pos = st.position.min(st.duration.max(0.1));
                    let sl = ui.add_sized([(ui.available_width() - 150.0).max(80.0), 18.0], egui::Slider::new(&mut pos, 0.0..=st.duration.max(0.1)).show_value(false));
                    if sl.drag_stopped() || (sl.changed() && !sl.dragged()) {
                        w.player.seek(pos);
                    }
                    ui.label(fmt_dur(st.duration as i64));
                    egui::ComboBox::from_id_salt("speed").selected_text(format!("{}x", st.speed)).show_ui(ui, |ui| {
                        for sp in [0.5f32, 0.75, 1.0, 1.25, 1.5, 2.0] {
                            if ui.selectable_label(false, format!("{sp}x")).clicked() {
                                w.player.set_speed(sp);
                            }
                        }
                    });
                });
            });
            if self.settings.arrow_seek && !ctx.egui_wants_keyboard_input() {
                let st = w.player.status();
                let step = self.settings.seek_seconds as f64;
                if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                    w.player.seek((st.position - step).max(0.0));
                }
                if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                    w.player.seek((st.position + step).min(st.duration));
                }
                if ctx.input(|i| i.key_pressed(egui::Key::Space)) {
                    w.player.set_paused(!w.player.is_paused());
                }
            }
        }
        if self.chat_open && !w.vod {
            let chat_font = self.chat_font;
            let logged = self.user.is_some();
            let resp = egui::Panel::right("chat")
                .resizable(true)
                .default_size(self.chat_width)
                .size_range(220.0..=700.0)
                .show(ui_root, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("채팅").strong());
                        ui.add(egui::Slider::new(&mut self.chat_font, 10.0..=24.0).text("글씨"));
                    });
                    ui.separator();
                    let h = ui.available_height() - 34.0;
                    egui::ScrollArea::vertical().max_height(h).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                        for l in &w.lines {
                            chat_line(ui, &l.ev, chat_font);
                        }
                    });
                    ui.horizontal(|ui| {
                        let r = ui.add(egui::TextEdit::singleline(&mut w.input).desired_width(ui.available_width() - 56.0).hint_text(if logged { "채팅 입력" } else { "채팅 입력 (로그인 필요)" }));
                        let send = ui.button("보내기").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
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
                    if !w.chat_err.is_empty() {
                        ui.label(RichText::new(&w.chat_err).small().color(Color32::LIGHT_RED));
                    }
                });
            self.chat_width = resp.response.rect.width();
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::BLACK)).show(ui_root, |ui| {
            let rect = ui.available_rect_before_wrap();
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
                            _ => rebuild = true,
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
                    ui.painter().text(rect.left_top() + egui::vec2(10.0, 8.0), egui::Align2::LEFT_TOP, t, egui::FontId::proportional(14.0), Color32::from_rgb(255, 220, 120));
                } else if let Some(m) = &w.reco_msg {
                    ui.painter().text(rect.left_top() + egui::vec2(10.0, 8.0), egui::Align2::LEFT_TOP, format!("자동 복구 실행: {m}"), egui::FontId::proportional(13.0), Color32::from_white_alpha(160));
                }
            }
            if self.settings.viewer_overlay && !w.vod {
                ui.painter().text(rect.right_top() + egui::vec2(-10.0, 8.0), egui::Align2::RIGHT_TOP, format!("시청 {}", fmt_num(w.viewers)), egui::FontId::proportional(14.0), Color32::from_white_alpha(200));
            }
            let msg = if !w.status_line.is_empty() {
                Some(w.status_line.clone())
            } else {
                match st.state {
                    PlayerState::Loading => Some("영상 불러오는 중…".into()),
                    PlayerState::Buffering => Some("버퍼링…".into()),
                    PlayerState::Error(e) => Some(format!("재생 오류: {e}")),
                    _ => None,
                }
            };
            if let Some(m) = msg {
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, m, egui::FontId::proportional(18.0), Color32::WHITE);
            }
        });
        if (toggle_hw || rebuild) && !w.vod {
            let (id, name, title, v) = (w.channel_id.clone(), w.name.clone(), w.title.clone(), w.viewers);
            self.start_watch(ctx, &id, &name, &title, v);
        }
        if back {
            self.stop_watch();
        }
    }
}

fn live_pick(l: &LiveSummary) -> (String, String, String, i64) {
    (
        l.channel_id().to_string(),
        l.channel.as_ref().map(|c| c.channel_name.clone()).unwrap_or_default(),
        l.live_title.clone(),
        l.concurrent_user_count,
    )
}

fn chat_line(ui: &mut egui::Ui, ev: &ChatEvent, font: f32) {
    match ev {
        ChatEvent::Message { sender, text, emojis, .. } => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for b in &sender.badges {
                    ui.add(egui::Image::new(b.clone()).fit_to_exact_size(egui::vec2(font + 2.0, font + 2.0)));
                }
                let color = match sender.role.as_str() {
                    "streamer" => Color32::from_rgb(255, 200, 80),
                    "streaming_chat_manager" => Color32::from_rgb(120, 220, 140),
                    _ => Color32::from_rgb(150, 190, 255),
                };
                ui.label(RichText::new(&sender.nickname).color(color).strong().size(font));
                emote_text(ui, text, emojis, font);
            });
        }
        ChatEvent::Donation { sender, amount, text, anonymous, emojis, .. } => {
            egui::Frame::NONE.fill(Color32::from_rgb(70, 50, 20)).corner_radius(4.0).inner_margin(4.0).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let n = if *anonymous { "익명의 후원자" } else { sender.nickname.as_str() };
                    ui.label(RichText::new(format!("후원 {n}  {amount}원")).strong().size(font).color(Color32::from_rgb(255, 210, 90)));
                    emote_text(ui, text, emojis, font);
                });
            });
        }
        ChatEvent::Subscription { nickname, months, .. } => {
            ui.label(RichText::new(format!("구독 {nickname}님이 구독했어요 ({months}개월)")).size(font).color(Color32::from_rgb(255, 150, 200)));
        }
        ChatEvent::Notice(t) => {
            ui.label(RichText::new(t).size(font).weak());
        }
        ChatEvent::Disconnected(e) => {
            ui.label(RichText::new(format!("채팅 연결이 끊겼어요 ({e})")).size(font).weak());
        }
        _ => {}
    }
}

fn emote_text(ui: &mut egui::Ui, text: &str, emojis: &std::collections::HashMap<String, String>, font: f32) {
    let mut rest = text;
    while let Some(s) = rest.find("{:") {
        if let Some(e) = rest[s..].find(":}") {
            let name = &rest[s + 2..s + e];
            if s > 0 {
                ui.label(RichText::new(&rest[..s]).size(font));
            }
            match emojis.get(name) {
                Some(u) => {
                    ui.add(egui::Image::new(u.clone()).fit_to_exact_size(egui::vec2(font * 1.8, font * 1.8)));
                }
                None => {
                    ui.label(RichText::new(format!("{{:{name}:}}")).size(font));
                }
            }
            rest = &rest[s + e + 2..];
        } else {
            break;
        }
    }
    if !rest.is_empty() {
        ui.label(RichText::new(rest).size(font));
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        self.pump(&ctx);
        if self.watch.is_some() {
            self.watch_ui(ui);
        } else {
            egui::CentralPanel::default().show(ui, |ui| self.home_ui(ui));
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Background loop: every 5 s read the 통나무 count of the watched channel and claim rewards.
fn start_log_worker(
    login: Arc<login::Store>,
    target: Arc<Mutex<Option<(String, String)>>>,
    auto: Arc<std::sync::atomic::AtomicBool>,
    hist: Vec<logs::LogEntry>,
    tx: Sender<Msg>,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        let mut claimer: Option<logs::Claimer<logs::UreqTransport>> = None;
        let mut last_channel = String::new();
        let mut hist = Some(hist);
        loop {
            std::thread::sleep(std::time::Duration::from_secs(5));
            let Some((ch, name)) = target.lock().unwrap().clone() else { continue };
            let Some(c) = login.cookies.lock().unwrap().clone() else { continue };
            let cookie = format!("NID_AUT={}; NID_SES={}", c.nid_aut, c.nid_ses);
            let cl = claimer.get_or_insert_with(|| {
                logs::Claimer::new(logs::UreqTransport::default(), cookie.clone(), logs::History::from_entries(hist.take().unwrap_or_default()))
            });
            cl.cookie = cookie;
            if ch != last_channel {
                cl.reset_channel();
                last_channel = ch.clone();
            }
            let t = cl.tick(&ch, &name, now_ms(), auto.load(Ordering::Relaxed));
            let amount = match t {
                logs::Tick::Idle { amount } | logs::Tick::Claimed { amount, .. } => Some(amount),
                _ => cl.last_amount,
            };
            if let Some(amount) = amount {
                let _ = tx.send(Msg::Log { amount, entries: cl.history.entries.clone() });
                ctx.request_repaint();
            }
        }
    });
}
