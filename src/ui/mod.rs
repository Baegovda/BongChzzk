//! egui screens (lead). Network work runs in threads and reports through `Msg`.
//! Layout: header.rs (top bar), sidebar.rs (left), home.rs (pages), watch.rs (player page),
//! chat_view.rs (chat), cards.rs (cards/grid), theme.rs (colors/icons), nav.rs (history).
use crate::api::{self, Category, ChannelInfo, Clip, FollowingItem, LiveSummary, Video};
use crate::chat::{ChatAuth, ChatClient, ChatEvent};
use crate::features::buffer_recovery as br;
use crate::features::{self, logs, settings::Settings};
use crate::login;
use crate::player::Player;
use crate::watcher::{LiveStarted, Watcher};
use eframe::egui;
use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

mod cards;
mod chat_view;
mod header;
mod home;
mod nav;
mod settings_view;
mod sidebar;
mod theme;
mod watch;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Tab {
    Following,
    Main,
    Recommended,
    Categories,
    Vod,
    Clips,
    Settings,
    Search,
}

/// A place the user can be (history entry).
#[derive(Clone)]
pub(crate) enum Screen {
    Tab(Tab),
    Category(Category),
    Search(String),
    Live { id: String, name: String, title: String, viewers: i64 },
    Vod { key: String, title: String, name: String, avatar: String, clip: bool },
}

impl PartialEq for Screen {
    fn eq(&self, o: &Self) -> bool {
        match (self, o) {
            (Screen::Tab(a), Screen::Tab(b)) => a == b,
            (Screen::Category(a), Screen::Category(b)) => a.category_type == b.category_type && a.category_id == b.category_id,
            (Screen::Search(a), Screen::Search(b)) => a == b,
            (Screen::Live { id: a, .. }, Screen::Live { id: b, .. }) => a == b,
            (Screen::Vod { key: a, .. }, Screen::Vod { key: b, .. }) => a == b,
            _ => false,
        }
    }
}

/// UI events collected while drawing and executed afterwards.
pub(crate) enum Act {
    Nav(Screen),
    Back,
    Forward,
    Reload,
    Fullscreen(bool),
    RestartWatch,
    ToggleSide,
    RefreshSide,
}

struct PlaybackInfo {
    master: String,
    chat_id: String,
    title: String,
    name: String,
    avatar: Option<String>,
    tags: Vec<String>,
    category: String,
    viewers: i64,
    followers: i64,
}

enum Msg {
    Side { live: Result<Vec<FollowingItem>, String>, all: Vec<FollowingItem> },
    Main(Result<Vec<LiveSummary>, String>),
    Home(Result<api::HomeRecommended, String>),
    Categories(Result<Vec<Category>, String>),
    CategoryLives(Result<Vec<LiveSummary>, String>),
    User(Result<api::UserStatus, String>),
    Vods(Result<Vec<Video>, String>),
    Search(Result<Vec<LiveSummary>, String>),
    VodPlayback { key: String, res: Result<String, String> },
    Viewers { channel_id: String, count: i64 },
    Followers { channel_id: String, count: i64 },
    Log { amount: u64, entries: Vec<logs::LogEntry> },
    Playback { channel_id: String, res: Result<PlaybackInfo, String> },
    SideCats(Result<Vec<Category>, String>),
    Channel { channel_id: String, info: ChannelInfo },
    Clips { channel_id: String, res: Result<Vec<Clip>, String> },
    Recs(Vec<Video>),
    Offline { channel_id: String },
}

pub(crate) enum Load<T> {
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

pub(crate) struct Watch {
    channel_id: String,
    name: String,
    title: String,
    viewers: i64,
    avatar: Option<String>,
    tags: Vec<String>,
    category: String,
    followers: i64,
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
    mute_prev: Option<f32>,
    recovery: br::Recovery,
    reco_msg: Option<String>,
    started: std::time::Instant,
    seek_drag: Option<f64>,
    last_move: std::time::Instant,
    clips: Load<Vec<Clip>>,
    offline: bool,
}

pub struct App {
    first_frame_logged: bool,
    data_marks: u8,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    client: Arc<api::Client>,
    tab: Tab,
    hist: nav::History<Screen>,
    acts: RefCell<Vec<Act>>,
    hero_idx: Cell<usize>,
    nav_frame: Cell<u64>,
    side_collapsed: bool,
    fullscreen: bool,
    mark_dirty_flag: bool,
    side: Load<()>,
    side_live: Vec<FollowingItem>,
    side_all: Vec<FollowingItem>,
    side_last: std::time::Instant,
    side_cats: Load<Vec<Category>>,
    side_fol_open: bool,
    side_fol_more: bool,
    side_cat_open: bool,
    side_cat_more: bool,
    recs: Vec<Video>,
    main: Load<Vec<LiveSummary>>,
    home: Load<api::HomeRecommended>,
    categories: Load<Vec<Category>>,
    cat_lives: Load<Vec<LiveSummary>>,
    cat_open: Option<Category>,
    vods: Load<Vec<Video>>,
    search_text: String,
    search_q: String,
    search: Load<Vec<LiveSummary>>,
    watch: Option<Watch>,
    hw_accel: bool,
    chat_open: bool,
    wide: bool,
    chat_width: f32,
    chat_font: f32,
    login: Arc<login::Store>,
    login_gen: u64,
    user: Option<String>,
    user_avatar: Option<String>,
    settings: Settings,
    settings_dirty: Option<std::time::Instant>,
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

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::setup_fonts(&cc.egui_ctx);
        crate::timing::mark("fonts");
        egui_extras::install_image_loaders(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx);
        let (tx, rx) = channel();
        let settings = features::settings::load();
        crate::timing::mark("settings");
        let interest_ids = Arc::new(Mutex::new(settings.interest.iter().map(|i| i.channel_id.clone()).collect::<Vec<_>>()));
        let client0 = Arc::new(api::Client::new(None));
        let (watcher, live_rx) = Watcher::start(client0, interest_ids.clone(), cc.egui_ctx.clone());
        let (toast_tx, toast_rx) = channel();
        crate::notify::set_click_sender(toast_tx);
        let log_target: Arc<Mutex<Option<(String, String)>>> = Arc::new(Mutex::new(None));
        let log_auto = Arc::new(std::sync::atomic::AtomicBool::new(settings.auto_log_power));
        crate::timing::mark("watcher");
        let login0 = login::start(cc.egui_ctx.clone());
        crate::timing::mark("login");
        start_log_worker(login0.clone(), log_target.clone(), log_auto.clone(), settings.log_history.clone(), tx.clone(), cc.egui_ctx.clone());
        let mut app = App {
            first_frame_logged: false,
            data_marks: 0,
            tx,
            rx,
            client: Arc::new(api::Client::new(None)),
            tab: Tab::Recommended,
            hist: nav::History::new(Screen::Tab(Tab::Recommended)),
            acts: RefCell::new(Vec::new()),
            hero_idx: Cell::new(0),
            nav_frame: Cell::new(u64::MAX),
            side_collapsed: false,
            fullscreen: false,
            mark_dirty_flag: false,
            side: Load::None,
            side_live: vec![],
            side_all: vec![],
            side_last: std::time::Instant::now(),
            side_cats: Load::None,
            side_fol_open: true,
            side_fol_more: false,
            side_cat_open: true,
            side_cat_more: false,
            recs: vec![],
            main: Load::None,
            home: Load::None,
            categories: Load::None,
            cat_lives: Load::None,
            cat_open: None,
            vods: Load::None,
            search_text: String::new(),
            search_q: String::new(),
            search: Load::None,
            watch: None,
            hw_accel: settings.hw_accel,
            chat_open: true,
            wide: settings.auto_wide,
            chat_width: settings.chat_panel_width,
            chat_font: if settings.chat_font_size == 0 { 14.0 } else { settings.chat_font_size as f32 },
            login: login0,
            login_gen: 0,
            user: None,
            user_avatar: None,
            settings,
            settings_dirty: None,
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
        app.refresh_side(&cc.egui_ctx);
        app.refresh_side_cats(&cc.egui_ctx);
        app.load_tab(&cc.egui_ctx);
        let a: Vec<String> = std::env::args().collect();
        if let Some(i) = a.iter().position(|x| x == "--tab") {
            let t = match a.get(i + 1).map(|s| s.as_str()) {
                Some("following") => Some(Tab::Following),
                Some("main") => Some(Tab::Main),
                Some("categories") => Some(Tab::Categories),
                Some("vod") => Some(Tab::Vod),
                Some("clips") => Some(Tab::Clips),
                Some("settings") => Some(Tab::Settings),
                _ => None,
            };
            if let Some(t) = t {
                app.navigate(&cc.egui_ctx, Screen::Tab(t));
            }
        }
        if let Some(i) = a.iter().position(|x| x == "--vod") {
            if let Some(id) = a.get(i + 1) {
                app.navigate(&cc.egui_ctx, Screen::Vod { key: format!("vod:{id}"), title: "시험".into(), name: String::new(), avatar: String::new(), clip: false });
            }
        }
        if let Some(i) = a.iter().position(|x| x == "--clip") {
            if let Some(id) = a.get(i + 1) {
                app.navigate(&cc.egui_ctx, Screen::Vod { key: format!("clip:{id}"), title: "시험".into(), name: String::new(), avatar: String::new(), clip: true });
            }
        }
        if let Some(i) = a.iter().position(|x| x == "--watch") {
            if let Some(id) = a.get(i + 1) {
                app.navigate(&cc.egui_ctx, Screen::Live { id: id.clone(), name: String::new(), title: String::new(), viewers: 0 });
            }
        }
        app
    }

    fn push(&self, a: Act) {
        self.acts.borrow_mut().push(a);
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
        self.refresh_side(ctx);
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

    /// Sidebar following list (live ones with viewer counts, plus offline ones).
    fn refresh_side(&mut self, ctx: &egui::Context) {
        self.side_last = std::time::Instant::now();
        if matches!(self.side, Load::None) {
            self.side = Load::Loading;
        }
        self.spawn(ctx, |c, tx| {
            let live = c.following_lives().map(|l| l.following_list.into_iter().filter(|f| f.is_live()).collect()).map_err(|e| {
                if e.needs_login() {
                    "login".to_string()
                } else {
                    e.to_string()
                }
            });
            let all = if live.is_ok() { c.followings(0, 50).map(|l| l.following_list).unwrap_or_default() } else { vec![] };
            let _ = tx.send(Msg::Side { live, all });
        });
    }

    /// Popular categories for the sidebar.
    fn refresh_side_cats(&mut self, ctx: &egui::Context) {
        if matches!(self.side_cats, Load::None) {
            self.side_cats = Load::Loading;
        }
        self.spawn(ctx, |c, tx| {
            let _ = tx.send(Msg::SideCats(c.categories(12, &Vec::new()).map(|p| p.data).map_err(|e| e.to_string())));
        });
    }

    fn load_tab(&mut self, ctx: &egui::Context) {
        match self.tab {
            Tab::Following => self.refresh_side(ctx),
            Tab::Main => self.load_main(ctx),
            Tab::Recommended => {
                self.load_home(ctx);
                self.load_main(ctx);
            }
            Tab::Settings => {}
            Tab::Search => {}
            Tab::Vod => {
                self.vods = Load::Loading;
                self.spawn(ctx, |c, tx| {
                    let _ = tx.send(Msg::Vods(c.recommended_videos(48, &Vec::new()).map(|p| p.data).map_err(|e| e.to_string())));
                });
            }
            Tab::Clips => self.load_home(ctx),
            Tab::Categories => {
                if let Some(cat) = self.cat_open.clone() {
                    self.open_category(ctx, cat);
                    return;
                }
                self.categories = Load::Loading;
                self.spawn(ctx, |c, tx| {
                    // the API allows at most 50 per page: take two pages
                    let r = c.categories(50, &Vec::new()).map(|p| {
                        let next = p.next_params();
                        let mut d = p.data;
                        if !next.is_empty() {
                            if let Ok(p2) = c.categories(50, &next) {
                                d.extend(p2.data);
                            }
                        }
                        d
                    }).map_err(|e| e.to_string());
                    let _ = tx.send(Msg::Categories(r));
                });
            }
        }
    }

    fn load_main(&mut self, ctx: &egui::Context) {
        self.main = Load::Loading;
        self.spawn(ctx, |c, tx| {
            let r = c.lives(48, &Vec::new()).map(|p| p.data).map_err(|e| e.to_string());
            let _ = tx.send(Msg::Main(r));
        });
    }

    fn load_home(&mut self, ctx: &egui::Context) {
        self.home = Load::Loading;
        self.spawn(ctx, |c, tx| {
            let _ = tx.send(Msg::Home(c.home_recommended().map_err(|e| e.to_string())));
        });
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

    fn run_search(&mut self, ctx: &egui::Context, q: String) {
        self.search_q = q.clone();
        self.search_text = q.clone();
        self.search = Load::Loading;
        self.spawn(ctx, move |c, tx| {
            let r = c
                .search_lives(&q, 40, &Vec::new())
                .map(|p| {
                    p.data
                        .into_iter()
                        .map(|s| {
                            let mut l = s.live;
                            if l.channel.is_none() {
                                l.channel = s.channel;
                            }
                            l
                        })
                        .collect()
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(Msg::Search(r));
        });
    }

    // ---------- navigation (history) ----------

    /// User-visible navigation: pushes a history entry and opens the screen.
    pub(crate) fn navigate(&mut self, ctx: &egui::Context, s: Screen) {
        if matches!(&s, Screen::Live { id, .. } if id.is_empty()) {
            return;
        }
        if let Screen::Tab(t) = &s {
            if self.watch.is_none() && self.tab == *t && self.cat_open.is_none() {
                if *t != Tab::Search {
                    self.load_tab(ctx);
                }
                return;
            }
        }
        self.hist.push(s.clone());
        self.apply_screen(ctx, s);
    }

    fn go_back(&mut self, ctx: &egui::Context) {
        if let Some(s) = self.hist.back() {
            self.apply_screen(ctx, s);
        }
    }

    fn go_forward(&mut self, ctx: &egui::Context) {
        if let Some(s) = self.hist.forward() {
            self.apply_screen(ctx, s);
        }
    }

    fn apply_screen(&mut self, ctx: &egui::Context, s: Screen) {
        match s {
            Screen::Live { id, name, title, viewers } => self.start_watch(ctx, &id, &name, &title, viewers),
            Screen::Vod { key, title, name, avatar, clip } => self.start_vod(ctx, key, title, name, avatar, clip),
            other => {
                self.stop_watch();
                match other {
                    Screen::Tab(t) => {
                        self.tab = t;
                        self.cat_open = None;
                        if t != Tab::Search {
                            self.load_tab(ctx);
                        }
                    }
                    Screen::Category(c) => {
                        self.tab = Tab::Categories;
                        self.open_category(ctx, c);
                    }
                    Screen::Search(q) => {
                        self.tab = Tab::Search;
                        self.cat_open = None;
                        self.run_search(ctx, q);
                    }
                    _ => {}
                }
            }
        }
    }

    fn run_acts(&mut self, ctx: &egui::Context) {
        let acts = std::mem::take(&mut *self.acts.borrow_mut());
        for a in acts {
            match a {
                Act::Nav(s) => self.navigate(ctx, s),
                Act::Back => self.go_back(ctx),
                Act::Forward => self.go_forward(ctx),
                Act::Reload => {
                    if self.watch.is_none() {
                        self.load_tab(ctx);
                    }
                }
                Act::Fullscreen(on) => {
                    self.fullscreen = on;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
                    // topmost while fullscreen so the Windows taskbar stays hidden
                    ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if on { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }));
                    if on {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                    crate::winfs::request(on);
                }
                Act::RestartWatch => {
                    if let Some(w) = &self.watch {
                        if !w.vod {
                            let (id, name, title, v) = (w.channel_id.clone(), w.name.clone(), w.title.clone(), w.viewers);
                            self.start_watch(ctx, &id, &name, &title, v);
                        }
                    }
                }
                Act::ToggleSide => self.side_collapsed = !self.side_collapsed,
                Act::RefreshSide => {
                    self.refresh_side(ctx);
                    self.refresh_side_cats(ctx);
                }
            }
        }
    }

    // ---------- playback ----------

    fn new_watch(&self, channel_id: &str, name: &str, title: &str, viewers: i64, vod: bool) -> Watch {
        Watch {
            channel_id: channel_id.into(),
            name: name.into(),
            title: title.into(),
            viewers,
            avatar: None,
            tags: vec![],
            category: String::new(),
            followers: 0,
            player: Player::new(self.hw_accel),
            chat: None,
            chat_rx: None,
            lines: vec![],
            input: String::new(),
            status_line: "불러오는 중…".into(),
            chat_err: String::new(),
            quality_applied: vod,
            vod,
            master_url: String::new(),
            volume: 1.0,
            mute_prev: None,
            recovery: br::Recovery::new(self.settings.buffer_config()),
            reco_msg: None,
            started: std::time::Instant::now(),
            seek_drag: None,
            last_move: std::time::Instant::now(),
            clips: Load::None,
            offline: false,
        }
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
        self.watch = Some(self.new_watch(channel_id, name, title, viewers, false));
        let id = channel_id.to_string();
        self.spawn(ctx, move |c, tx| {
            if let Ok(ch) = c.channel(&id) {
                let _ = tx.send(Msg::Channel { channel_id: id.clone(), info: ch });
            }
            let clips = c.channel_clips(&id, 20, "RECENT", &Vec::new()).map(|p| p.data).map_err(|e| e.to_string());
            let _ = tx.send(Msg::Clips { channel_id: id.clone(), res: clips });
            let res = c
                .live_playback(&id)
                .map(|(d, p)| PlaybackInfo {
                    master: p.master_url,
                    chat_id: d.chat_channel_id.clone().unwrap_or_default(),
                    title: d.live_title.clone(),
                    name: d.channel.as_ref().map(|c| c.channel_name.clone()).unwrap_or_default(),
                    avatar: d.channel.as_ref().and_then(|c| c.channel_image_url.clone()),
                    tags: d.tags.clone(),
                    category: d.live_category_value.clone().unwrap_or_default(),
                    viewers: d.concurrent_user_count,
                    followers: d.channel.as_ref().map(|c| c.follower_count).unwrap_or(0),
                })
                .map_err(|e| e.to_string());
            if res.is_err() && c.live_status(&id).map(|s| s.status != "OPEN").unwrap_or(false) {
                let _ = tx.send(Msg::Offline { channel_id: id.clone() });
                if let Ok(p) = c.recommended_videos(6, &Vec::new()) {
                    let _ = tx.send(Msg::Recs(p.data));
                }
                return;
            }
            let _ = tx.send(Msg::Playback { channel_id: id, res });
        });
    }

    fn start_vod(&mut self, ctx: &egui::Context, key: String, title: String, name: String, avatar: String, clip: bool) {
        self.stop_watch();
        let mut w = self.new_watch(&key, &name, &title, 0, true);
        if !avatar.is_empty() {
            w.avatar = Some(avatar);
        }
        self.watch = Some(w);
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
        if self.fullscreen {
            self.fullscreen = false;
            // viewport command is sent from `ui()` via ctx when this flag flips; see exit_fullscreen_if_needed
        }
    }

    fn pump(&mut self, ctx: &egui::Context) {
        self.apply_login(ctx, true);
        while let Ok(m) = self.rx.try_recv() {
            if self.data_marks < 6 {
                self.data_marks += 1;
                crate::timing::mark(&format!("data #{}", self.data_marks));
            }
            match m {
                Msg::User(r) => match r {
                    Ok(u) if u.logged_in => {
                        self.user = Some(u.nickname.unwrap_or_else(|| "로그인됨".into()));
                        self.user_avatar = u.profile_image_url;
                    }
                    _ => {
                        self.user = None;
                        self.user_avatar = None;
                    }
                },
                Msg::Side { live, all } => {
                    match live {
                        Ok(l) => {
                            self.side_live = l;
                            self.side_all = all;
                            self.side = Load::Done(());
                        }
                        Err(e) => {
                            self.side_live.clear();
                            self.side_all.clear();
                            self.side = Load::Failed(e);
                        }
                    }
                }
                Msg::Vods(r) => self.vods = Load::from(r),
                Msg::Search(r) => self.search = Load::from(r),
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
                Msg::Followers { channel_id, count } => {
                    if let Some(w) = self.watch.as_mut().filter(|w| w.channel_id == channel_id) {
                        if count > 0 {
                            w.followers = count;
                        }
                    }
                }
                Msg::Log { amount, entries } => {
                    self.log_amount = Some(amount);
                    if entries != self.settings.log_history {
                        self.settings.log_history = entries;
                        self.mark_dirty();
                    }
                }
                Msg::SideCats(r) => self.side_cats = Load::from(r),
                Msg::Recs(v) => self.recs = v,
                Msg::Channel { channel_id, info } => {
                    if let Some(w) = self.watch.as_mut().filter(|w| w.channel_id == channel_id) {
                        if w.name.is_empty() {
                            w.name = info.channel_name.clone();
                        }
                        if w.avatar.is_none() {
                            w.avatar = info.channel_image_url.clone();
                        }
                        if info.follower_count > 0 {
                            w.followers = info.follower_count;
                        }
                    }
                }
                Msg::Clips { channel_id, res } => {
                    if let Some(w) = self.watch.as_mut().filter(|w| w.channel_id == channel_id) {
                        w.clips = Load::from(res);
                    }
                }
                Msg::Offline { channel_id } => {
                    if let Some(w) = self.watch.as_mut().filter(|w| w.channel_id == channel_id) {
                        w.offline = true;
                        w.status_line.clear();
                    }
                }
                Msg::Main(r) => self.main = Load::from(r),
                Msg::Home(r) => self.home = Load::from(r),
                Msg::Categories(r) => self.categories = Load::from(r),
                Msg::CategoryLives(r) => self.cat_lives = Load::from(r),
                Msg::Playback { channel_id, res } => {
                    let auth = self.auth();
                    if let Some(w) = self.watch.as_mut().filter(|w| w.channel_id == channel_id) {
                        match res {
                            Ok(info) => {
                                w.master_url = info.master.clone();
                                if w.name.is_empty() {
                                    w.name = info.name.clone();
                                }
                                if !info.title.is_empty() {
                                    w.title = info.title.clone();
                                }
                                if w.viewers == 0 {
                                    w.viewers = info.viewers;
                                }
                                if info.followers > 0 {
                                    w.followers = info.followers;
                                }
                                w.avatar = info.avatar.clone();
                                w.tags = info.tags.clone();
                                w.category = info.category.clone();
                                w.player.set_volume(w.volume);
                                w.player.play_hls(info.master);
                                w.status_line.clear();
                                if !info.chat_id.is_empty() {
                                    let c = ChatClient::connect(info.chat_id, auth.clone());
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
                self.navigate(ctx, Screen::Live { id: ev.channel_id.clone(), name: ev.name.clone(), title: ev.title.clone(), viewers: 0 });
            }
        }
        while let Ok(id) = self.toast_rx.try_recv() {
            self.show_window(ctx);
            if self.watch.as_ref().map(|w| w.channel_id != id).unwrap_or(true) {
                self.navigate(ctx, Screen::Live { id, name: String::new(), title: String::new(), viewers: 0 });
            }
        }
        // viewer count every 30 s
        if let Some(w) = &self.watch {
            if !w.vod && self.last_viewer_poll.elapsed() > std::time::Duration::from_secs(30) {
                self.last_viewer_poll = std::time::Instant::now();
                let id = w.channel_id.clone();
                self.spawn(ctx, move |c, tx| {
                    if let Ok(st) = c.live_status(&id) {
                        let _ = tx.send(Msg::Viewers { channel_id: id, count: st.concurrent_user_count });
                    }
                });
            }
        }
        // sidebar following list every 60 s (only when logged in)
        if self.side_last.elapsed() > std::time::Duration::from_secs(60) && self.auth().is_some() {
            self.refresh_side(ctx);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(30));
        self.log_auto.store(self.settings.auto_log_power, Ordering::Relaxed);
        self.save_settings_if_due();
    }

    fn nav_keys(&self, ctx: &egui::Context) {
        let (back, fwd) = ctx.input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Extra1) || (i.modifiers.alt && i.key_pressed(egui::Key::ArrowLeft)),
                i.pointer.button_pressed(egui::PointerButton::Extra2) || (i.modifiers.alt && i.key_pressed(egui::Key::ArrowRight)),
            )
        });
        if (back || fwd) && self.nav_frame.get() == ctx.cumulative_frame_nr() {
            return;
        }
        self.nav_frame.set(ctx.cumulative_frame_nr());
        if back {
            self.push(Act::Back);
        } else if fwd {
            self.push(Act::Forward);
        }
    }
}

pub(crate) fn live_screen(l: &LiveSummary) -> Screen {
    Screen::Live {
        id: l.channel_id().to_string(),
        name: l.channel.as_ref().map(|c| c.channel_name.clone()).unwrap_or_default(),
        title: l.live_title.clone(),
        viewers: l.concurrent_user_count,
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.first_frame_logged {
            self.first_frame_logged = true;
            crate::timing::mark("first frame");
        }
        crate::timing::maybe_finish(self.data_marks >= 6);
        if ctx.input(|i| i.viewport().close_requested()) {
            // closing the window ends the whole program at once (no tray): save, then exit the process
            // so no worker thread (player, chat, watcher) can keep it alive.
            self.settings.hw_accel = self.hw_accel;
            self.settings.chat_panel_width = self.chat_width;
            let _ = features::settings::save(&self.settings);
            std::process::exit(0);
        }
        self.pump(&ctx);
        self.nav_keys(&ctx);
        let was_fs = self.fullscreen;
        let watching = self.watch.is_some();
        if !watching && self.fullscreen {
            self.fullscreen = false;
        }
        if was_fs && !self.fullscreen {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
            crate::winfs::request(false);
        }
        crate::winfs::tick();
        if crate::winfs::busy() {
            ctx.request_repaint();
        }
        if self.fullscreen && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.push(Act::Fullscreen(false));
        }
        if !(self.fullscreen && watching) && !(watching && self.wide) {
            self.header(ui);
            self.sidebar(ui);
        }
        if watching {
            self.watch_page(ui);
        } else {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG)).show(ui, |ui| self.page(ui));
        }
        self.run_acts(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tabs_distinct() {
        assert_ne!(Tab::Main, Tab::Recommended);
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

