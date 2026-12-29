//! 手続の一覧・登記所の一覧・記載例。すべて申請用総合ソフトに同梱のデータから読む。

use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use unicode_normalization::UnicodeNormalization;

use crate::archive::decode_text;
use crate::error::{Error, IoContext, Result};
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
        let doc = Document::parse(&read_text(install, "様式/申請書分類.xml")?)?;
        let abolished = abolished(&read_text(install, "Resources/HaishiYoshikiJohoData.csv")?);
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

/// 登記所一覧の種類。値は様式の「提出先情報識別」と同じ番号。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OfficeKind {
    RealEstate,
    Map,
    Drawing,
    Commercial,
    CommercialCertificate,
    Deposit,
}

impl OfficeKind {
    pub const ALL: [(Self, &'static str, &'static str, &'static str); 6] = [
        (Self::RealEstate, "01", "information_f", "不動産"),
        (Self::Map, "02", "information_m", "地図"),
        (Self::Drawing, "03", "information_d", "図面"),
        (Self::Commercial, "04", "information_b", "商業・法人"),
        (
            Self::CommercialCertificate,
            "05",
            "information_o",
            "商業・法人の証明書",
        ),
        (Self::Deposit, "06", "information_k", "供託"),
    ];

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.iter().find(|k| k.1 == code).map(|k| k.0)
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.iter().find(|k| k.3 == label).map(|k| k.0)
    }

    pub fn label(self) -> &'static str {
        self.row().3
    }

    fn row(self) -> &'static (Self, &'static str, &'static str, &'static str) {
        &Self::ALL[self as usize]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Office {
    pub code: String,
    pub prefecture: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ServiceCenter {
    pub code: String,
    /// 証明書の交付を受け持つ登記所のコード。
    pub office_code: String,
    pub prefecture: String,
    pub name: String,
    /// 元のソフトは、不動産と商業・法人で別々の有効期間を見る。
    pub for_real_estate: bool,
    pub for_commercial: bool,
}

pub struct Offices {
    lists: HashMap<OfficeKind, Vec<Office>>,
    pub centers: Vec<ServiceCenter>,
}

impl Offices {
    /// `today` に有効な登記所と証明サービスセンターだけを読む。
    pub fn load(install: &Install, today: NaiveDate) -> Result<Self> {
        let today = today.format("%Y%m%d").to_string();
        let mut lists = HashMap::new();
        for (kind, _, dir, _) in OfficeKind::ALL {
            let text = read_text(
                install,
                &format!("Resources/Site_inf/{dir}/site_information.csv"),
            )?;
            lists.insert(kind, parse_offices(&text, &today));
        }
        let text = read_text(
            install,
            "Resources/Site_inf/information_sc/service_center_information.csv",
        )?;
        Ok(Self {
            lists,
            centers: parse_centers(&text, &today),
        })
    }

    pub fn list(&self, kind: OfficeKind) -> &[Office] {
        self.lists.get(&kind).map_or(&[], Vec::as_slice)
    }

    pub fn get(&self, kind: OfficeKind, code: &str) -> Result<&Office> {
        self.list(kind)
            .iter()
            .find(|o| o.code == code)
            .ok_or_else(|| {
                Error::msg(format!(
                    "登記所コード {code} は「{}」の一覧にありません。find_office で調べてください",
                    kind.label()
                ))
            })
    }

    pub fn center(&self, kind: OfficeKind, code: &str) -> Result<&ServiceCenter> {
        self.centers
            .iter()
            .filter(|c| match kind {
                OfficeKind::Commercial | OfficeKind::CommercialCertificate => c.for_commercial,
                _ => c.for_real_estate,
            })
            .find(|c| c.code == code)
            .ok_or_else(|| {
                Error::msg(format!(
                    "証明サービスセンターのコード {code} は「{}」の一覧にありません。find_office で調べてください",
                    kind.label()
                ))
            })
    }
}

/// 終了日は 0 時の時刻つきで現在時刻と比べられるため、当日には一覧から外れる
/// （`TokishoRepository.FindByTokishoKubun` 0x425854 の検索条件）。
fn valid_on(columns: &[&str], start: usize, today: &str) -> bool {
    columns.get(start).is_some_and(|d| *d <= today)
        && columns.get(start + 1).is_some_and(|d| today < *d)
}

fn parse_offices(csv: &str, today: &str) -> Vec<Office> {
    csv.lines()
        .skip(1)
        .map(|line| line.trim().split(',').collect::<Vec<_>>())
        .filter(|c| valid_on(c, 4, today))
        .map(|c| Office {
            code: c[1].to_owned(),
            prefecture: c[2].to_owned(),
            name: c[3].to_owned(),
        })
        .collect()
}

fn parse_centers(csv: &str, today: &str) -> Vec<ServiceCenter> {
    csv.lines()
        .skip(1)
        .map(|line| line.trim().split(',').collect::<Vec<_>>())
        .filter(|c| c.len() == 9)
        .map(|c| ServiceCenter {
            code: c[1].to_owned(),
            office_code: c[2].to_owned(),
            prefecture: c[3].to_owned(),
            name: c[4].to_owned(),
            for_real_estate: valid_on(&c, 5, today),
            for_commercial: valid_on(&c, 7, today),
        })
        .filter(|c| c.for_real_estate || c.for_commercial)
        .collect()
}

/// 「登記すべき事項」の記載例。
pub struct Example {
    pub group: String,
    pub title: String,
    pub body: String,
}

pub fn examples(install: &Install) -> Result<Vec<Example>> {
    let doc = Document::parse(&read_text(install, "Resources/SakuseiRei.xml")?)?;
    let groups: HashMap<String, String> = doc
        .root
        .elements()
        .filter(|e| e.name == "SHUBETSU")
        .filter_map(|e| Some((e.child("TABLEID")?.text(), e.child("SHUBETSUNAME")?.text())))
        .collect();
    Ok(doc
        .root
        .elements()
        .filter_map(|e| {
            let title = e.child("REINAME")?.text();
            Some(Example {
                group: groups.get(&e.name)?.clone(),
                title: title
                    .trim_start_matches(|c: char| c.is_ascii_digit() || c == '-')
                    .to_owned(),
                body: e.child("REIVALUE")?.text().replace("\r\n", "\n"),
            })
        })
        .collect())
}

fn read_text(install: &Install, relative: &str) -> Result<String> {
    let bytes = std::fs::read(install.path(relative))
        .context(format!("申請用総合ソフトの {relative} を読めません"))?;
    Ok(decode_text(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 期間内の登記所だけを読む() {
        let csv = "0,0165,20251201,,,\r\n1,0100,東京都,東京法務局,20051205,99991231\r\n\
                   2,0999,東京都,廃止支局,20051205,20100101\r\n3,0998,東京都,将来支局,29990101,99991231";
        let offices = parse_offices(csv, "20261229");
        assert_eq!(offices.len(), 1);
        assert_eq!(
            (offices[0].code.as_str(), offices[0].name.as_str()),
            ("0100", "東京法務局")
        );
    }

    #[test]
    fn 終了日の当日は一覧から外れる() {
        let csv = "0,0165,20251201,,,\r\n1,0997,東京都,移転支局,20051205,20261229";
        assert_eq!(parse_offices(csv, "20261228").len(), 1);
        assert!(parse_offices(csv, "20261229").is_empty());
    }

    #[test]
    fn 証明サービスセンターは用途ごとの期間を見る() {
        let csv = "0,0014,20260723,,,,,,\r\n\
                   1,010001,0124,東京都,甲,20140623,20200101,20140623,99991231\r\n\
                   1,010002,0124,東京都,乙,20140623,20200101,20140623,20200101";
        let centers = parse_centers(csv, "20261229");
        assert_eq!(centers.len(), 1);
        assert!(!centers[0].for_real_estate && centers[0].for_commercial);
    }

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

    #[test]
    fn 種類の番号と並びが一致する() {
        for (index, (kind, code, _, label)) in OfficeKind::ALL.into_iter().enumerate() {
            assert_eq!(kind as usize, index);
            assert_eq!(OfficeKind::from_code(code), Some(kind));
            assert_eq!(OfficeKind::from_label(label), Some(kind));
        }
    }
}
