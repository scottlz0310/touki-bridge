//! 会話の画面。

use std::path::PathBuf;

use eframe::egui::{self, Align, Color32, Key, Layout, Modifiers, ScrollArea, TextEdit};

use super::theme;
use crate::chat::{Event, Launch, Session, find_claude};
use crate::error::{Error, IoContext, Result};
use crate::settings;

const EXAMPLES: [&str; 4] = [
    "住宅ローンを払い終えたので、抵当権を消したい",
    "会社の登記事項証明書を郵送で受け取りたい",
    "株式会社の役員が変わったので届け出たい",
    "土地の登記事項証明書を請求したい",
];

enum Entry {
    User(String),
    Assistant(String),
    Problem(String),
}

pub struct Consult {
    entries: Vec<Entry>,
    input: String,
    session: Option<Session>,
    working: Option<&'static str>,
    claude: Option<PathBuf>,
    settings_dir: Option<PathBuf>,
    drafts_dir: Option<PathBuf>,
    consented: bool,
}

impl Consult {
    pub fn new(drafts_dir: Option<PathBuf>) -> Self {
        let settings_dir = settings::app_dir().ok();
        Self {
            entries: Vec::new(),
            input: String::new(),
            session: None,
            working: None,
            claude: find_claude(),
            consented: settings_dir.as_deref().is_some_and(settings::consented),
            settings_dir,
            drafts_dir,
        }
    }

    pub fn prefill(&mut self, text: String) {
        self.input = text;
    }

    /// 下書きが増えた可能性があれば true を返す。
    pub fn show(&mut self, ui: &mut egui::Ui, ready: bool) -> bool {
        let changed = self.receive();
        let can_talk = ready && self.consented && self.claude.is_some();
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            self.composer(ui, can_talk);
            ui.add_space(4.0);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ScrollArea::vertical()
                    .auto_shrink(false)
                    .stick_to_bottom(!self.entries.is_empty())
                    .show(ui, |ui| self.conversation(ui, can_talk));
            });
        });
        changed
    }

    fn receive(&mut self) -> bool {
        let mut turn_finished = false;
        let mut failed = false;
        if let Some(session) = &self.session {
            while let Ok(event) = session.events.try_recv() {
                match event {
                    Event::Text(text) => self.entries.push(Entry::Assistant(text)),
                    Event::Working(label) => self.working = Some(label),
                    Event::TurnDone => {
                        self.working = None;
                        turn_finished = true;
                    }
                    Event::Failed(reason) => {
                        self.entries.push(Entry::Problem(reason));
                        self.working = None;
                        failed = true;
                        break;
                    }
                }
            }
        }
        if failed {
            self.session = None;
        }
        turn_finished || failed
    }

    fn conversation(&mut self, ui: &mut egui::Ui, can_talk: bool) {
        if self.entries.is_empty() {
            self.welcome(ui, can_talk);
            return;
        }
        for entry in &self.entries {
            match entry {
                Entry::User(text) => {
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        ui.set_max_width(ui.available_width() * 0.8);
                        bubble(ui, theme::ACCENT_SOFT, theme::INK, text);
                    });
                }
                Entry::Assistant(text) => {
                    ui.scope(|ui| {
                        ui.set_max_width(ui.available_width() * 0.92);
                        bubble(ui, theme::SURFACE, theme::INK, text);
                    });
                }
                Entry::Problem(text) => {
                    bubble(ui, theme::ALERT_SOFT, theme::ALERT, text);
                }
            }
            ui.add_space(4.0);
        }
        if let Some(label) = self.working {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(18.0));
                ui.label(theme::muted(label));
            });
        }
    }

    fn welcome(&mut self, ui: &mut egui::Ui, can_talk: bool) {
        ui.add_space(12.0);
        ui.label(theme::bold("どんな手続をしたいですか", 26.0));
        ui.add_space(2.0);
        ui.label(theme::body(
            "ふだんの言葉で書いてください。合う様式を探し、必要なことを尋ねながら、\
             申請用総合ソフトに取り込める下書きを作ります。",
        ));
        ui.label(theme::muted(
            "このアプリが申請を送ることはありません。内容の確認、署名、送信、納付はご自身で行います。",
        ));
        ui.add_space(12.0);
        if self.claude.is_none() {
            theme::card(theme::ALERT_SOFT).show(ui, |ui| {
                ui.label("この PC に Claude Code が見つからないため、ここでは会話できません。");
                ui.label("「手続を探す」はそのまま使えます。別の AI を使うときは「ほかの AI とつなぐ」を開いてください。");
                if ui.button("もう一度探す").clicked() {
                    self.claude = find_claude();
                }
            });
            return;
        }
        if !self.consented {
            self.consent(ui);
            return;
        }
        ui.label(theme::muted("たとえば"));
        for example in EXAMPLES {
            if ui
                .add_enabled(can_talk, egui::Button::new(example))
                .clicked()
            {
                self.input = example.to_owned();
            }
        }
    }

    fn consent(&mut self, ui: &mut egui::Ui) {
        theme::outlined_card().show(ui, |ui| {
            ui.label(theme::heading("はじめる前に"));
            ui.label(theme::body("ここに書いた内容と、下書きに入れる名前や住所などは、Anthropic 社の Claude に送られます。\
                 この PC の Claude Code の契約と利用枠を使います。"));
            ui.label(theme::body("パスワード、暗証番号、登記識別情報、マイナンバーは書かないでください。"));
            ui.label(theme::muted("会話はこのアプリには保存されません。下書きファイルだけがドキュメントフォルダーに残ります。"));
            ui.add_space(4.0);
            if ui.add(theme::primary_button("同意してはじめる")).clicked() {
                let saved = self.settings_dir.as_deref().map(settings::save_consent);
                if let Some(Err(error)) = saved {
                    self.entries.push(Entry::Problem(error.to_string()));
                }
                self.consented = true;
            }
        });
    }

    fn composer(&mut self, ui: &mut egui::Ui, can_talk: bool) {
        let busy = self.working.is_some();
        ui.horizontal(|ui| {
            if busy {
                if ui.button("止める").clicked() {
                    self.stop();
                }
            } else {
                let ready = can_talk && !self.input.trim().is_empty();
                if ui
                    .add_enabled(ready, theme::primary_button("送る"))
                    .clicked()
                {
                    self.submit(ui.ctx());
                }
            }
            if !self.entries.is_empty() && ui.button("新しい相談").clicked() {
                self.entries.clear();
                self.session = None;
                self.working = None;
            }
            ui.label(theme::muted("Ctrl + Enter でも送れます"));
        });
        let hint = if can_talk {
            "ここに書いてください"
        } else {
            "準備ができると書けるようになります"
        };
        let edit = TextEdit::multiline(&mut self.input)
            .hint_text(hint)
            .desired_rows(3)
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::same(10));
        let response = ui.add_enabled(can_talk, edit);
        let sent =
            response.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        if sent && !busy {
            self.submit(ui.ctx());
        }
    }

    fn stop(&mut self) {
        self.session = None;
        self.working = None;
        self.entries.push(Entry::Problem(
            "止めました。次に送ると、ここまでの会話を覚えていない状態で始まります。".to_owned(),
        ));
    }

    fn submit(&mut self, ctx: &egui::Context) {
        let text = self.input.trim().to_owned();
        if text.is_empty() {
            return;
        }
        if let Err(error) = self.send(ctx, &text) {
            self.session = None;
            self.entries.push(Entry::Problem(error.to_string()));
            return;
        }
        self.input.clear();
        self.entries.push(Entry::User(text));
        self.working = Some("考えています");
    }

    fn send(&mut self, ctx: &egui::Context, text: &str) -> Result<()> {
        let missing = || Error::msg("Claude Code が見つかりません");
        if self.session.is_none() {
            let claude = self.claude.as_deref().ok_or_else(missing)?;
            let dir = settings::app_dir()?;
            let exe = std::env::current_exe().context("このアプリの場所が分かりません")?;
            let ctx = ctx.clone();
            self.session = Some(Session::start(
                &Launch {
                    claude,
                    bridge: &exe,
                    drafts: self.drafts_dir.as_deref(),
                    work_dir: &dir,
                },
                move || ctx.request_repaint(),
            )?);
        }
        self.session.as_mut().ok_or_else(missing)?.send(text)
    }
}

fn bubble(ui: &mut egui::Ui, fill: Color32, ink: Color32, text: &str) {
    theme::card(fill).show(ui, |ui| {
        ui.add(
            egui::Label::new(theme::body(text).color(ink))
                .wrap()
                .halign(Align::LEFT)
                .selectable(true),
        );
    });
}
