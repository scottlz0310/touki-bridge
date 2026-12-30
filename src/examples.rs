//! 「登記すべき事項」の記載例。申請用総合ソフトに同梱のデータから読む。

use std::collections::HashMap;

use crate::error::Result;
use crate::install::Install;
use crate::xml::Document;

pub struct Example {
    pub group: String,
    pub title: String,
    pub body: String,
}

pub fn load(install: &Install) -> Result<Vec<Example>> {
    parse(&install.read_text("Resources/SakuseiRei.xml")?)
}

/// 題名か会社の種類に、すべての語を含むもの。空の検索語ならすべて返す。
pub fn search<'a>(examples: &'a [Example], query: &str) -> Vec<&'a Example> {
    examples
        .iter()
        .filter(|e| {
            query
                .split_whitespace()
                .all(|w| e.title.contains(w) || e.group.contains(w))
        })
        .collect()
}

fn parse(xml: &str) -> Result<Vec<Example>> {
    let doc = Document::parse(xml)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 記載例を読みすべての語を含むものを探す() {
        let xml = "<例><SHUBETSU><TABLEID>T1</TABLEID><SHUBETSUNAME>株式会社</SHUBETSUNAME></SHUBETSU>\
            <SHUBETSU><TABLEID>T2</TABLEID><SHUBETSUNAME>合同会社</SHUBETSUNAME></SHUBETSU>\
            <T1><REINAME>1-2役員変更</REINAME><REIVALUE>甲&#13;&#10;乙</REIVALUE></T1>\
            <T2><REINAME>3本店移転</REINAME><REIVALUE>丙</REIVALUE></T2>\
            <T9><REINAME>種類なし</REINAME><REIVALUE>丁</REIVALUE></T9></例>";
        let examples = parse(xml).unwrap();
        assert_eq!(examples[0].body, "甲\n乙");
        for (query, expected) in [
            ("", vec!["役員変更", "本店移転"]),
            ("会社 変更", vec!["役員変更"]),
            ("合同会社", vec!["本店移転"]),
            ("合同会社 役員", vec![]),
        ] {
            let titles: Vec<_> = search(&examples, query)
                .iter()
                .map(|e| e.title.as_str())
                .collect();
            assert_eq!(titles, expected, "{query}");
        }
    }
}
