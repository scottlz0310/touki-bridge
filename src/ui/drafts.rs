//! 作った下書きの一覧と、取り込みの手順。

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText, ScrollArea};

use super::theme;
use crate::draft_list::DraftList;
use crate::error::{Error, IoContext, Result};
use crate::import_guide::IMPORT_STEPS;
use crate::install::Install;

pub struct Drafts {
    list: DraftList,
}

impl Drafts {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            list: DraftList::new(dir),
        }
    }

    pub fn reload(&mut self) {
        self.list.reload();
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(theme::heading("できた下書き"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("更新").clicked() {
                    self.reload();
                }
            });
        });
        if let Some(problem) = self.list.problem() {
            ui.label(RichText::new(problem).color(theme::ALERT));
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if self.list.items().is_empty() {
                ui.label(theme::muted(
                    "まだありません。相談がまとまると、ここに下書きが並びます。",
                ));
            } else {
                self.list(ui);
                self.detail(ui);
            }
            ui.add_space(10.0);
            steps(ui);
            ui.add_space(4.0);
            if ui.button("申請用総合ソフトを開く").clicked() {
                self.list
                    .set_problem(open_original().err().map(|e| e.to_string()));
            }
        });
    }

    fn list(&mut self, ui: &mut egui::Ui) {
        let mut clicked = None;
        for (index, draft) in self.list.items().iter().enumerate() {
            let label = format!("{}\n{}", draft.case.title, draft.case.updated);
            let button = egui::Button::selectable(self.list.selected() == index, label)
                .min_size(egui::vec2(ui.available_width(), 0.0));
            if ui.add(button).clicked() {
                clicked = Some(index);
            }
        }
        if let Some(index) = clicked {
            self.list.select(index);
        }
    }

    fn detail(&mut self, ui: &mut egui::Ui) {
        let Some(draft) = self.list.items().get(self.list.selected()) else {
            return;
        };
        let mut problem = None;
        ui.add_space(4.0);
        theme::card(theme::PAPER).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(theme::body(&draft.case.procedure_name));
            if !draft.case.office.is_empty() {
                ui.label(theme::muted(format!("提出先 {}", draft.case.office)));
            }
            ui.collapsing("入っている内容を見る", |ui| {
                for (path, value) in &draft.case.values {
                    ui.label(theme::muted(short_path(path)));
                    ui.label(theme::body(value));
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(theme::primary_button("ファイルの場所をコピー"))
                    .clicked()
                {
                    ui.ctx().copy_text(draft.path.display().to_string());
                }
                if ui.button("フォルダーを開く").clicked() {
                    problem = reveal(&draft.path).err();
                }
            });
        });
        if let Some(error) = problem {
            self.list.set_problem(Some(error.to_string()));
        }
    }
}

fn steps(ui: &mut egui::Ui) {
    ui.label(theme::heading("申請用総合ソフトへの取り込み方"));
    for (index, step) in IMPORT_STEPS.iter().enumerate() {
        ui.horizontal_top(|ui| {
            ui.label(theme::body((index + 1).to_string()).color(theme::ACCENT));
            ui.add(egui::Label::new(theme::body(*step)).wrap());
        });
    }
}

/// 見出しのうち、読む人に意味のある後ろの 2 つだけを出す。
fn short_path(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').collect();
    parts[parts.len().saturating_sub(2)..].join("：")
}

fn reveal(path: &Path) -> Result<()> {
    let mut command = std::process::Command::new("explorer.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // explorer は「/select,"場所"」という独自の書き方しか受け付けない。
        command.raw_arg(format!("/select,\"{}\"", path.display()));
    }
    #[cfg(not(windows))]
    command.arg(path);
    command.spawn().context("フォルダーを開けません")?;
    Ok(())
}

fn open_original() -> Result<()> {
    let shortcut = Install::shortcut().ok_or_else(|| {
        Error::msg("起動用のショートカットが見つかりません。スタートメニューから申請用総合ソフトを開いてください")
    })?;
    std::process::Command::new("explorer.exe")
        .arg(shortcut)
        .spawn()
        .context("申請用総合ソフトを開けません")?;
    Ok(())
}
