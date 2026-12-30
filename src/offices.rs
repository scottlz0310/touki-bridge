//! 登記所と証明サービスセンターの一覧。申請用総合ソフトに同梱のデータから読む。

use std::collections::HashMap;

use chrono::NaiveDate;

use crate::error::{Error, Result};
use crate::install::Install;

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

    pub(crate) fn code(self) -> &'static str {
        self.row().1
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
    centers: Vec<ServiceCenter>,
}

impl Offices {
    /// `today` に有効な登記所と証明サービスセンターだけを読む。
    pub fn load(install: &Install, today: NaiveDate) -> Result<Self> {
        let today = today.format("%Y%m%d").to_string();
        let mut lists = HashMap::new();
        for (kind, _, dir, _) in OfficeKind::ALL {
            let text =
                install.read_text(&format!("Resources/Site_inf/{dir}/site_information.csv"))?;
            lists.insert(kind, parse_offices(&text, &today));
        }
        let text = install
            .read_text("Resources/Site_inf/information_sc/service_center_information.csv")?;
        Ok(Self {
            lists,
            centers: parse_centers(&text, &today),
        })
    }

    pub fn list(&self, kind: OfficeKind) -> &[Office] {
        self.lists.get(&kind).map_or(&[], Vec::as_slice)
    }

    /// 都道府県名か登記所名に、すべての語を含むもの。語がコードと同じでもよい。
    pub fn search(&self, kind: OfficeKind, query: &str) -> Vec<&Office> {
        self.list(kind)
            .iter()
            .filter(|o| matches(query, &o.prefecture, &o.name, &o.code))
            .collect()
    }

    /// 探し方は `search` と同じ。
    pub fn search_centers(&self, query: &str) -> Vec<&ServiceCenter> {
        self.centers
            .iter()
            .filter(|c| matches(query, &c.prefecture, &c.name, &c.code))
            .collect()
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

fn matches(query: &str, prefecture: &str, name: &str, code: &str) -> bool {
    query
        .split_whitespace()
        .all(|w| prefecture.contains(w) || name.contains(w) || code == w)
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
    fn 種類の番号と並びが一致する() {
        for (index, (kind, code, _, label)) in OfficeKind::ALL.into_iter().enumerate() {
            assert_eq!(kind as usize, index);
            assert_eq!(kind.code(), code);
            assert_eq!(OfficeKind::from_code(code), Some(kind));
            assert_eq!(OfficeKind::from_label(label), Some(kind));
        }
    }

    #[test]
    fn 名前の一部とコードの全体で探す() {
        for (query, expected) in [
            ("", true),
            ("東京 新宿", true),
            ("0100", true),
            ("東京 0100", true),
            ("010", false),
            ("東京 大阪", false),
        ] {
            assert_eq!(
                matches(query, "東京都", "新宿出張所", "0100"),
                expected,
                "{query}"
            );
        }
    }
}
