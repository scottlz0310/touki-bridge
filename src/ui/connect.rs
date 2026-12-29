//! 外部の AI アプリから橋渡しの機能を使うための案内。

use eframe::egui::{self, RichText, ScrollArea};

use super::theme;
use crate::error::Result;
use crate::registration::{Guide, guides, this_app};

pub struct Connect {
    guides: Result<Vec<Guide>>,
    copied: Option<usize>,
}

impl Connect {
    pub fn new() -> Self {
        Self {
            guides: this_app().map(|exe| guides(&exe)),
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
            let guides = match &self.guides {
                Ok(guides) => guides,
                Err(error) => {
                    let text = format!("登録の内容を用意できません。{error}");
                    ui.label(RichText::new(text).color(theme::ALERT));
                    return;
                }
            };
            for (index, guide) in guides.iter().enumerate() {
                theme::outlined_card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(theme::bold(guide.app, 15.0));
                        ui.label(theme::muted(guide.how));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let done = self.copied == Some(index);
                            if ui.button(if done { "コピーしました" } else { "コピー" }).clicked() {
                                ui.ctx().copy_text(guide.text.clone());
                                self.copied = Some(index);
                            }
                        });
                    });
                    ui.add(egui::Label::new(RichText::new(&guide.text).monospace()).wrap().selectable(true));
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;

    #[test]
    fn 登録の内容を用意できなければ理由を出す() {
        let mut connect = Connect {
            guides: Err(Error::msg("場所が分かりません")),
            copied: None,
        };
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            connect.show(ui);
        });
        output.textures_delta.clear();
        let shown = output.shapes.iter().any(|s| {
            matches!(&s.shape, egui::Shape::Text(t)
                if t.galley.text() == "登録の内容を用意できません。場所が分かりません")
        });
        assert!(shown);
    }
}
