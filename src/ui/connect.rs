//! 外部の AI アプリから橋渡しの機能を使うための案内。

use eframe::egui::{self, RichText, ScrollArea};

use super::theme;
use crate::chat::mcp_config;

pub struct Connect {
    entries: Vec<(&'static str, &'static str, String)>,
    copied: Option<usize>,
}

impl Connect {
    pub fn new() -> Self {
        let entries = std::env::current_exe()
            .map(|exe| {
                let path = exe.display();
                let config =
                    serde_json::to_string_pretty(&mcp_config(&exe, None)).unwrap_or_default();
                vec![
                    (
                        "Claude Code",
                        "ターミナルに貼り付けて実行します。",
                        format!("claude mcp add --scope user shinsei -- \"{path}\" --mcp"),
                    ),
                    (
                        "Codex",
                        "ターミナルに貼り付けて実行します。",
                        format!("codex mcp add shinsei -- \"{path}\" --mcp"),
                    ),
                    (
                        "そのほかの MCP 対応アプリ",
                        "アプリの MCP の設定に貼り付けます。",
                        config,
                    ),
                ]
            })
            .unwrap_or_default();
        Self {
            entries,
            copied: None,
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.label(theme::heading("ほかの AI とつなぐ"));
            ui.label(theme::body(
                "ふだん使っている AI アプリからも、同じ機能（手続を探す、欄を調べる、点検する、下書きを作る）を呼び出せます。\
                 使う AI の設定に、下の内容を一度だけ登録してください。",
            ));
            ui.label(theme::muted(
                "つないだ AI にも、申請の送信や署名はできません。入力した内容は、その AI の提供元に送られます。",
            ));
            ui.add_space(8.0);
            for (index, (name, guide, text)) in self.entries.iter().enumerate() {
                theme::outlined_card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(theme::bold(*name, 15.0));
                        ui.label(theme::muted(*guide));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let done = self.copied == Some(index);
                            if ui.button(if done { "コピーしました" } else { "コピー" }).clicked() {
                                ui.ctx().copy_text(text.clone());
                                self.copied = Some(index);
                            }
                        });
                    });
                    ui.add(egui::Label::new(RichText::new(text).monospace()).wrap().selectable(true));
                });
            }
        });
    }
}
