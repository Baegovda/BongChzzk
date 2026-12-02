//! cargo run --example settings_demo : shows the settings screen standalone.
#[path = "../src/features/mod.rs"]
#[allow(unused)]
mod features;
#[path = "../src/ui/settings_view.rs"]
#[allow(unused)]
mod settings_view;

use eframe::egui;
use std::sync::Arc;


struct App {
    s: features::settings::Settings,
    ctx: settings_view::SettingsCtx,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            if settings_view::show(ui, &mut self.s, &mut self.ctx) {
                eprintln!("changed");
            }
        });
    }
}

fn main() {
    let mut s = features::settings::Settings::default();
    features::interest::add(&mut s.interest, "4de764d9dad3b25602284be6db3ac647", "예시");
    s.log_history.push(features::logs::LogEntry { at_ms: 1_780_000_000_000, channel: "x".into(), name: "스트리머".into(), reward: Some(10), gained: Some(10), status: features::logs::ClaimStatus::Ok, ..Default::default() });
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([620.0, 800.0]).with_title("settings demo"), ..Default::default() };
    eframe::run_native("settings-demo", options, Box::new(move |cc| {
        let mut fonts = egui::FontDefinitions::default();
        if let Ok(b) = std::fs::read("C:\\Windows\\Fonts\\malgun.ttf") {
            fonts.font_data.insert("malgun".into(), Arc::new(egui::FontData::from_owned(b)));
            fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "malgun".into());
        }
        cc.egui_ctx.set_fonts(fonts);
        Ok(Box::new(App { s, ctx: settings_view::SettingsCtx { log_total: 12345, log_count_now: Some(678), toast: "안녕하세요".into(), logged_in_name: Some("봉".into()) } }))
    })).unwrap();
}
