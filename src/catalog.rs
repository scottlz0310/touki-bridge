//! 手続の一覧と検索。申請用総合ソフトに同梱のデータから読む。

use std::collections::HashSet;

use unicode_normalization::UnicodeNormalization;

use crate::error::{Error, Result};
use crate::install::Install;
use crate::xml::{Document, Element};

#[derive(Debug, Clone)]
pub struct Procedure {
    pub id: String,
    pub name: String,
    /// 大分類から順に並べた分類名。
    pub categories: Vec<String>,
}

impl Procedure {
    /// 取下書は到達済みの元の申請から作るものなので、単独の下書きは作れない。
    pub fn is_withdrawal(&self) -> bool {
        self.name.starts_with("取下書") || self.categories.iter().any(|c| c.starts_with("取下書"))
    }
}

pub struct Catalog {
    pub release: String,
    pub procedures: Vec<Procedure>,
}

impl Catalog {
    pub fn load(install: &Install) -> Result<Self> {
        let doc = Document::parse(&install.read_text("様式/申請書分類.xml")?)?;
        let abolished = abolished(&install.read_text("Resources/HaishiYoshikiJohoData.csv")?);
        let mut procedures = Vec::new();
        collect(&doc.root, &mut Vec::new(), &mut procedures);
        procedures.retain(|p| !abolished.contains(&p.id));
        Ok(Self {
            release: doc.root.attr("リリース日").unwrap_or_default().to_owned(),
            procedures,
        })
    }

    pub fn get(&self, id: &str) -> Result<&Procedure> {
        self.procedures.iter().find(|p| p.id == id).ok_or_else(|| {
            Error::msg(format!(
                "手続 {id} はありません。search_procedures で調べてください"
            ))
        })
    }

    /// 言葉の一致度が高い順に返す。空の検索語なら分類順にすべて返す。
    pub fn search(&self, query: &str) -> Vec<&Procedure> {
        let words: Vec<String> = query.split_whitespace().map(fold).collect();
        if words.is_empty() {
            return self.procedures.iter().collect();
        }
        let mut scored: Vec<(f64, &Procedure)> = self
            .procedures
            .iter()
            .filter_map(|p| {
                let name = fold(&p.name);
                let all = fold(&p.categories.concat());
                let score: f64 = words
                    .iter()
                    .map(|w| similarity(w, &name) + 0.4 * similarity(w, &all))
                    .sum();
                // 同点なら、名前が短い（特殊な条件の付かない）様式を先に出す。
                (score > 0.3).then_some((score - name.chars().count() as f64 * 1e-4, p))
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        scored.into_iter().map(|(_, p)| p).collect()
    }
}

fn collect(element: &Element, trail: &mut Vec<String>, out: &mut Vec<Procedure>) {
    for child in element.elements() {
        if child.name == "様式" {
            if let Some(id) = child.attr("ID") {
                out.push(Procedure {
                    id: id.to_owned(),
                    name: child.text().trim().to_owned(),
                    categories: trail.clone(),
                });
            }
            continue;
        }
        let label = child
            .attr("名称")
            .or_else(|| child.attr("category"))
            .unwrap_or_default();
        trail.push(label.to_owned());
        collect(child, trail, out);
        trail.pop();
    }
}

/// 元のソフトは廃止日を見ず、一覧に載っていれば廃止として扱う（`Utility.CheckHaishiYoshiki` 0x472ac0）。
fn abolished(csv: &str) -> HashSet<String> {
    csv.lines()
        .filter_map(|line| line.split_once(','))
        .filter(|(id, _)| id.starts_with("HM"))
        .map(|(id, _)| id.to_owned())
        .collect()
}

fn fold(text: &str) -> String {
    text.nfkc()
        .flat_map(char::to_lowercase)
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// 検索語がそのまま含まれれば 1 以上（長い語ほど高い）、そうでなければ 2 文字ずつの一致割合。
fn similarity(word: &str, text: &str) -> f64 {
    let chars: Vec<char> = word.chars().collect();
    if text.contains(word) {
        return 1.0 + 0.3 * chars.len() as f64;
    }
    if chars.len() < 3 {
        return 0.0;
    }
    let hits = chars
        .windows(2)
        .filter(|pair| text.contains(&pair.iter().collect::<String>()))
        .count();
    let ratio = hits as f64 / (chars.len() - 1) as f64;
    if ratio >= 0.5 { ratio } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 廃止日が先でも廃止として扱う() {
        let ids = abolished("2,2026/1/13\r\nHM0601000200001,2099/9/1");
        assert_eq!(ids, HashSet::from(["HM0601000200001".to_owned()]));
    }

    #[test]
    fn 似た言葉ほど点が高い() {
        assert!(
            similarity("所有権移転", "登記申請書(所有権移転)")
                > similarity("所有権移転", "所有権の移転")
        );
        assert!(similarity("所有権移転", "所有権の移転") > 0.0);
        assert_eq!(similarity("供託", "登記"), 0.0);
    }
}
