//! 画面。判断や変換は持たず、各部品を呼んで結果を並べる。

mod connect;
mod consult;
mod drafts;
mod search;
pub mod theme;

use std::path::PathBuf;

use eframe::egui::{self, Align, CentralPanel, Frame, Layout, Margin, Panel, RichText};

use crate::catalog::Catalog;
use crate::error::{Error, Result};
use crate::install::Install;
use crate::registration::this_app;

/// 画像を撮る前に描く回数。文字や配置が落ち着くのを待つ。
const FRAMES_BEFORE_SHOT: u32 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Consult,
    Search,
    Connect,
}

impl Tab {
    const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Consult, "consult", "相談する"),
        (Self::Search, "search", "手続を探す"),
        (Self::Connect, "connect", "ほかの AI とつなぐ"),
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|t| t.1 == name).map(|t| t.0)
    }
}

#[derive(Default)]
pub struct Options {
    pub screenshot: Option<PathBuf>,
    pub tab: Tab,
    /// 下書きの保存先を変えるとき。
    pub drafts: Option<PathBuf>,
}

pub fn run(options: Options) -> Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("申請ブリッジ")
        .with_inner_size([1180.0, 780.0])
        .with_min_inner_size([860.0, 560.0]);
    if options.screenshot.is_some() {
        viewport = viewport
            .with_active(false)
            .with_window_level(egui::WindowLevel::AlwaysOnBottom);
    }
    let native = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "申請ブリッジ",
        native,
        Box::new(|cc| {
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(App::new(options)))
        }),
    )
    .map_err(|e| Error::msg(format!("画面を開けません: {e}")))
}

struct App {
    tab: Tab,
    install: std::result::Result<Install, String>,
    consult: consult::Consult,
    drafts: drafts::Drafts,
    search: search::Search,
    connect: connect::Connect,
    screenshot: Option<PathBuf>,
    frames: u32,
}

impl App {
    fn new(options: Options) -> Self {
        let mut app = Self {
            tab: options.tab,
            install: Err(String::new()),
            consult: consult::Consult::new(options.drafts.clone()),
            drafts: drafts::Drafts::new(options.drafts),
            search: search::Search::default(),
            connect: connect::Connect::new(this_app()),
            screenshot: options.screenshot,
            frames: 0,
        };
        app.detect();
        app
    }

    fn detect(&mut self) {
        let found = Install::find().and_then(|i| Ok((Catalog::load(&i)?, i)));
        self.install = match found {
            Ok((catalog, install)) => {
                self.search.set_catalog(catalog);
                Ok(install)
            }
            Err(error) => Err(error.to_string()),
        };
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(theme::bold("申請ブリッジ", 20.0));
            ui.add_space(18.0);
            for (tab, _, label) in Tab::ALL {
                ui.selectable_value(&mut self.tab, tab, label);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                match &self.install {
                    Ok(install) => {
                        ui.label(theme::muted(format!(
                            "申請用総合ソフト {} とつながっています",
                            install.version
                        )));
                    }
                    Err(error) => {
                        let error = error.clone();
                        if ui.button("もう一度探す").clicked() {
                            self.detect();
                        }
                        ui.label(
                            RichText::new("申請用総合ソフトが見つかりません").color(theme::ALERT),
                        )
                        .on_hover_text(error);
                    }
                }
            });
        });
    }

    /// 画像の保存は確認用。ほかのウィンドウの邪魔をせず、撮り終えたら閉じる。
    fn take_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = &self.screenshot else { return };
        ctx.request_repaint();
        self.frames += 1;
        if self.frames != FRAMES_BEFORE_SHOT {
            return;
        }
        let path = path.clone();
        let handle = ctx.clone();
        ctx.request_screenshot(move |shot| {
            if let Err(error) = save_png(&path, &shot) {
                eprintln!("画像を保存できません: {error}");
            }
            handle.send_viewport_cmd(egui::ViewportCommand::Close);
            handle.request_repaint();
        });
    }
}

fn save_png(path: &std::path::Path, shot: &egui::ColorImage) -> std::result::Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let bytes: Vec<u8> = shot.pixels().iter().flat_map(|p| p.to_array()).collect();
    let width = u32::try_from(shot.resolution()[0]).map_err(|e| e.to_string())?;
    let height = u32::try_from(shot.resolution()[1]).map_err(|e| e.to_string())?;
    image::save_buffer(path, &bytes, width, height, image::ColorType::Rgba8)
        .map_err(|e| e.to_string())
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        Panel::top("header")
            .frame(
                Frame::new()
                    .fill(theme::SURFACE)
                    .inner_margin(Margin::symmetric(20, 10)),
            )
            .show(ui, |ui| self.header(ui));
        match self.tab {
            Tab::Consult => {
                Panel::right("drafts")
                    .frame(
                        Frame::new()
                            .fill(theme::SURFACE)
                            .inner_margin(Margin::same(18)),
                    )
                    .default_size(400.0)
                    .size_range(330.0..=560.0)
                    .show(ui, |ui| self.drafts.show(ui));
                let ready = self.install.is_ok();
                CentralPanel::default().frame(page_frame()).show(ui, |ui| {
                    if self.consult.show(ui, ready) {
                        self.drafts.reload();
                    }
                });
            }
            Tab::Search => {
                let mut ask = None;
                CentralPanel::default()
                    .frame(page_frame())
                    .show(ui, |ui| ask = self.search.show(ui));
                if let Some(text) = ask {
                    self.consult.prefill(text);
                    self.tab = Tab::Consult;
                }
            }
            Tab::Connect => {
                CentralPanel::default()
                    .frame(page_frame())
                    .show(ui, |ui| self.connect.show(ui));
            }
        }
        self.take_screenshot(&ctx);
    }
}

fn page_frame() -> Frame {
    Frame::new()
        .fill(theme::PAPER)
        .inner_margin(Margin::symmetric(24, 18))
}
