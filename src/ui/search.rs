//! AI を使わずに手続を探す画面。

use eframe::egui::{self, ScrollArea, TextEdit};

use super::theme;
use crate::catalog::Catalog;

#[derive(Default)]
pub struct Search {
    catalog: Option<Catalog>,
    query: String,
    /// 検索結果。`catalog.procedures` の番号。
    hits: Vec<usize>,
}

impl Search {
    pub fn set_catalog(&mut self, catalog: Catalog) {
        self.catalog = Some(catalog);
        self.refresh();
    }

    fn refresh(&mut self) {
        let Some(catalog) = &self.catalog else { return };
        self.hits = catalog
            .search(&self.query)
            .into_iter()
            .filter_map(|hit| catalog.procedures.iter().position(|p| p.id == hit.id))
            .collect();
    }

    /// 「この手続を相談する」が押されたら、会話に入れる文を返す。
    pub fn show(&mut self, ui: &mut egui::Ui) -> Option<String> {
        ui.label(theme::heading("手続を探す"));
        let Some(release) = self.catalog.as_ref().map(|c| c.release.clone()) else {
            ui.label("申請用総合ソフトが見つからないため、一覧を表示できません。");
            return None;
        };
        let edit = TextEdit::singleline(&mut self.query)
            .hint_text("例: 抵当権 抹消")
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::same(10));
        if ui.add(edit).changed() {
            self.refresh();
        }
        ui.label(theme::muted(format!(
            "{}件（申請用総合ソフトの様式 {release} 公開分）",
            self.hits.len()
        )));
        let catalog = self.catalog.as_ref()?;
        let mut ask = None;
        const ROW: f32 = 72.0;
        ScrollArea::vertical().auto_shrink(false).show_rows(
            ui,
            ROW,
            self.hits.len(),
            |ui, rows| {
                for index in rows {
                    let procedure = &catalog.procedures[self.hits[index]];
                    ui.allocate_ui(egui::vec2(ui.available_width(), ROW), |ui| {
                        ui.set_min_height(ROW);
                        theme::outlined_card().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("相談する").clicked() {
                                            ask = Some(format!(
                                                "「{}」（{}）の下書きを作りたいです。",
                                                procedure.name, procedure.id
                                            ));
                                        }
                                        ui.vertical(|ui| {
                                            let name = theme::bold(&procedure.name, 15.0);
                                            ui.add(egui::Label::new(name).truncate());
                                            let trail = procedure.categories.join(" ＞ ");
                                            ui.add(
                                                egui::Label::new(theme::muted(trail)).truncate(),
                                            );
                                        });
                                    },
                                );
                            });
                        });
                    });
                }
            },
        );
        ask
    }
}
