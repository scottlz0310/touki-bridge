//! 様式の中で、書き換えてよい場所と増やせる場所の判定。

use super::{Form, Step, generic, parse_path};
use crate::error::{Error, Result};

/// 利用者や LLM が直接書き換えてはいけない場所。
pub fn is_protected(steps: &[Step]) -> bool {
    let second = steps.get(1).map_or("", |s| s.name.as_str());
    let last = steps.last().map_or("", |s| s.name.as_str());
    matches!(
        second,
        "申請書区分" | "申請情報" | "補正申請" | "表題情報" | "制御情報"
    ) || second.starts_with("補正元")
        || matches!(
            last,
            "提出先情報識別" | "提出先コード" | "提出先名称" | "管轄情報識別"
        )
}

pub(crate) fn guard(steps: &[Step], path: &str) -> Result<()> {
    if is_protected(steps) {
        return Err(Error::msg(format!(
            "{path} は申請用総合ソフトが管理する欄なので変更できません"
        )));
    }
    Ok(())
}

pub(crate) fn repeat_paths(form: &Form) -> Result<Vec<String>> {
    let mut lines: Vec<String> = Vec::new();
    for path in form.fields.iter().flat_map(|f| &f.repeats) {
        let steps = parse_path(path)?;
        let pattern = generic(&steps);
        if !is_protected(&steps) && !lines.contains(&pattern) {
            lines.push(pattern);
        }
    }
    for sample in &form.family.samples {
        if !lines.contains(&sample.path) && form.places.contains(&sample.path) {
            lines.push(sample.path.clone());
        }
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form::{Family, Field, Kind, Sample};
    use crate::msxml::Stylesheet;
    use crate::rules::Rules;
    use crate::xml::{Document, Element};
    use std::collections::HashSet;
    use std::rc::Rc;

    #[test]
    fn 管理された欄は書けない() {
        let cases = [
            ("/登記申請書/申請情報/手続ID", true),
            ("/登記申請書/補正元委任状/x", true),
            ("/登記申請書/制御情報/提出先コード", true),
            ("/登記申請書/制御情報/操作制御", true),
            ("/申請書/申請内容/提出先情報識別", true),
            ("/登記申請書/申請書情報/申請人情報/氏名", false),
        ];
        for (path, expected) in cases {
            assert_eq!(is_protected(&parse_path(path).unwrap()), expected, "{path}");
        }
    }

    #[test]
    fn 管理された欄は理由を添えて断る() {
        for (path, allowed) in [
            ("/申請書/本文/氏名", true),
            ("/申請書/申請情報/手続ID", false),
        ] {
            let result = guard(&parse_path(path).unwrap(), path);
            assert_eq!(result.is_ok(), allowed, "{path}");
            if let Err(error) = result {
                assert_eq!(
                    error.to_string(),
                    format!("{path} は申請用総合ソフトが管理する欄なので変更できません")
                );
            }
        }
    }

    #[test]
    fn 増やせる場所は管理された欄と使えない手本を除いて重複なく並べる() {
        let field = |path: &str, repeats: &[&str]| Field {
            path: path.to_owned(),
            kind: Kind::Text,
            rules: Rules::default(),
            hint: String::new(),
            ids: Vec::new(),
            repeats: repeats.iter().map(|r| (*r).to_owned()).collect(),
            shown: Vec::new(),
        };
        let sample = |path: &str| Sample {
            path: path.to_owned(),
            label: "土地".to_owned(),
            element: Element::new("物件"),
        };
        let form = Form {
            id: "HM0000000000001".to_owned(),
            template: Document::parse("<申請書/>").unwrap(),
            index: Document::parse("<a/>").unwrap(),
            display_xsl: Vec::new(),
            fields: vec![
                field("/申請書/本文/権利者/氏名", &["/申請書/本文/権利者"]),
                field("/申請書/本文/権利者[2]/氏名", &["/申請書/本文/権利者[2]"]),
                field("/申請書/申請情報/添付/名称", &["/申請書/申請情報/添付"]),
            ],
            family: Rc::new(Family {
                paths: HashSet::new(),
                samples: vec![
                    sample("/申請書/本文/物件"),
                    sample("/申請書/本文/物件"),
                    sample("/申請書/本文/ほかの様式の物件"),
                ],
            }),
            places: HashSet::from(["/申請書/本文/物件".to_owned()]),
            sheet: Rc::new(empty_sheet()),
        };
        assert_eq!(
            repeat_paths(&form).unwrap(),
            ["/申請書/本文/権利者", "/申請書/本文/物件"]
        );
    }

    fn empty_sheet() -> Stylesheet {
        let path = std::env::temp_dir().join(format!("touki-access-{}.xsl", std::process::id()));
        std::fs::write(
            &path,
            r#"<xsl:stylesheet version="1.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform"/>"#,
        )
        .unwrap();
        let sheet = Stylesheet::load(&path);
        std::fs::remove_file(&path).unwrap();
        sheet.unwrap()
    }
}
