//! 作った下書きの一覧と、取り込みの手順。

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText, ScrollArea};

use super::theme;
use crate::error::{Error, IoContext, Result};
use crate::export_reader::{self, Case};
use crate::import_guide::IMPORT_STEPS;
use crate::install::Install;
use crate::settings::drafts_dir;

const LIST_LIMIT: usize = 30;

struct Draft {
    path: PathBuf,
    case: Case,
}

pub struct Drafts {
    /// 指定が無ければ標準の保存先を使う。
    dir: Option<PathBuf>,
    items: Vec<Draft>,
    selected: usize,
    problem: Option<String>,
}

impl Drafts {
    pub fn new(dir: Option<PathBuf>) -> Self {
        let mut drafts = Self {
            dir,
            items: Vec::new(),
            selected: 0,
            problem: None,
        };
        drafts.reload();
        drafts
    }

    pub fn reload(&mut self) {
        let keep = self.items.get(self.selected).map(|d| d.path.clone());
        let newest = self.items.first().map(|d| d.path.clone());
        let dir = self.dir.clone().map_or_else(drafts_dir, Ok);
        match dir.and_then(|dir| load(&dir)) {
            Ok((items, problems)) => {
                self.items = items;
                self.problem = (!problems.is_empty()).then(|| problems.join("\n"));
            }
            Err(error) => self.problem = Some(error.to_string()),
        }
        // 新しい下書きができたらそれを、変わりなければ見ていたものを選ぶ。
        let grew = self.items.first().map(|d| d.path.clone()) != newest;
        self.selected = keep
            .filter(|_| !grew)
            .and_then(|path| self.items.iter().position(|d| d.path == path))
            .unwrap_or_default();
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
        if let Some(problem) = &self.problem {
            ui.label(RichText::new(problem).color(theme::ALERT));
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if self.items.is_empty() {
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
                self.problem = open_original().err().map(|e| e.to_string());
            }
        });
    }

    fn list(&mut self, ui: &mut egui::Ui) {
        for (index, draft) in self.items.iter().enumerate() {
            let label = format!("{}\n{}", draft.case.title, draft.case.updated);
            let button = egui::Button::selectable(self.selected == index, label)
                .min_size(egui::vec2(ui.available_width(), 0.0));
            if ui.add(button).clicked() {
                self.selected = index;
            }
        }
    }

    fn detail(&mut self, ui: &mut egui::Ui) {
        let Some(draft) = self.items.get(self.selected) else {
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
            self.problem = Some(error.to_string());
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

/// 読めないファイルがあっても残りは表示し、読めなかった理由を添えて返す。
fn load(dir: &Path) -> Result<(Vec<Draft>, Vec<String>)> {
    if !dir.is_dir() {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(dir).context("下書きのフォルダーを開けません")? {
        let path = entry.context("下書きのフォルダーを読めません")?.path();
        if path.extension().is_some_and(|e| e == "zip") {
            paths.push(path);
        }
    }
    // 名前が作成日時で始まるので、名前の逆順が新しい順になる。
    paths.sort_by(|a, b| b.cmp(a));
    let mut items = Vec::new();
    let mut problems = Vec::new();
    for path in paths.into_iter().take(LIST_LIMIT) {
        match export_reader::read_draft(&path) {
            Ok(case) => items.push(Draft { path, case }),
            Err(error) => problems.push(format!("{}: {error}", path.display())),
        }
    }
    Ok((items, problems))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 読めないファイルがあっても止まらない() {
        let dir = std::env::temp_dir().join(format!("touki-drafts-{}", std::process::id()));
        assert!(load(&dir).unwrap().0.is_empty());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.zip"), b"broken").unwrap();
        std::fs::write(dir.join("b.txt"), b"ignored").unwrap();
        let (items, problems) = load(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((items.len(), problems.len()), (0, 1));
    }

    #[test]
    fn 下書き一覧は番号のない作成中の単一案件だけに絞る() {
        use crate::archive::write;
        let dir = std::env::temp_dir().join(format!("touki-list-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        for (name, count, outer, inner, status) in [
            ("draft", 1, "", "", "1"),
            ("multi", 2, "", "", "1"),
            ("outer", 1, "123", "", "1"),
            ("inner", 1, "", "123", "1"),
            ("done", 1, "", "", "2"),
        ] {
            let info = format!(
                "<info><ShinseiAnken><TetsuzukiID>ID</TetsuzukiID><ShinseiBango>{inner}</ShinseiBango><ShoriJokyoKubun>{status}</ShoriJokyoKubun></ShinseiAnken></info>"
            );
            let case = write(&[
                ("info.xml".into(), info.into_bytes()),
                ("署名・送信/ID.xml".into(), b"<form/>".to_vec()),
            ])
            .unwrap();
            let mut entries = Vec::new();
            let mut export = String::from("<export><データ種類>申請データ</データ種類>");
            for i in 0..count {
                export.push_str(&format!("<申請データ><ファイル名>{i}.zip</ファイル名><申請番号>{outer}</申請番号></申請データ>"));
                entries.push((format!("{i}.zip"), case.clone()));
            }
            export.push_str("</export>");
            entries.push(("export.xml".into(), export.into_bytes()));
            let path = dir.join(format!("{name}.zip"));
            std::fs::write(&path, write(&entries).unwrap()).unwrap();
            assert_eq!(export_reader::read(&path).unwrap().len(), count);
        }
        let (items, problems) = load(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].path, dir.join("draft.zip"));
        assert_eq!(problems.len(), 4);
    }
}
