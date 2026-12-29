//! 元のソフトの編集画面（HTML）から、入力欄を取り出す。

use std::collections::HashMap;

use scraper::{ElementRef, Html, Selector};

use super::canonical;
use crate::error::{Error, Result};
use crate::rules::{Rules, url_decode};

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Text,
    Multiline,
    Choice(Vec<String>),
    Hidden,
}

#[derive(Debug, Clone)]
pub struct Field {
    pub path: String,
    pub kind: Kind,
    pub rules: Rules,
    pub hint: String,
    pub ids: Vec<String>,
    /// 画面が番号付きで扱っている（増やせる）まとまりの場所。
    pub repeats: Vec<String>,
    /// 画面に表示されている値（選択欄では選ばれている値）。
    pub shown: Vec<String>,
}

pub(super) fn extract_fields(html: &str) -> Result<Vec<Field>> {
    let document = Html::parse_document(html);
    let controls = Selector::parse("input, select, textarea")
        .map_err(|e| Error::msg(format!("入力欄の検索条件が不正です: {e}")))?;
    let options = Selector::parse("option")
        .map_err(|e| Error::msg(format!("選択肢の検索条件が不正です: {e}")))?;
    let mut fields: Vec<Field> = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    for control in document.select(&controls) {
        let Some((path, repeats)) = control_path(&control)? else {
            continue;
        };
        let attr = |name: &str| control.value().attr(name).unwrap_or_default();
        let kind_name = attr("type").to_ascii_lowercase();
        let mut shown = Vec::new();
        let kind = match (control.value().name(), kind_name.as_str()) {
            ("textarea", _) => {
                shown.push(control.text().collect::<String>());
                Kind::Multiline
            }
            ("select", _) => {
                let mut choices = Vec::new();
                for option in control.select(&options) {
                    let value = option
                        .value()
                        .attr("value")
                        .map(str::to_owned)
                        .unwrap_or_else(|| option.text().collect());
                    if option.value().attr("selected").is_some() {
                        shown.push(value.clone());
                    }
                    choices.push(value);
                }
                Kind::Choice(choices)
            }
            // チェック欄は、押したときに入る値が動作の指定（on:'要', off:'否'）にだけ書かれている。
            (_, "checkbox") => {
                shown.push(attr("value").to_owned());
                match (
                    quoted(attr("onclick"), "on:"),
                    quoted(attr("onclick"), "off:"),
                ) {
                    (Some(on), Some(off)) => Kind::Choice(vec![on, off]),
                    _ => {
                        if control.value().attr("checked").is_none() {
                            shown.clear();
                        }
                        Kind::Choice(vec![attr("value").to_owned()])
                    }
                }
            }
            (_, "radio") => {
                if control.value().attr("checked").is_some() {
                    shown.push(attr("value").to_owned());
                }
                Kind::Choice(vec![attr("value").to_owned()])
            }
            (_, "button" | "submit" | "reset" | "image") => continue,
            _ if kind_name == "hidden"
                || attr("style").replace(' ', "").contains("display:none") =>
            {
                shown.push(attr("value").to_owned());
                Kind::Hidden
            }
            _ => {
                shown.push(attr("value").to_owned());
                Kind::Text
            }
        };
        let rules = Rules::parse(attr("valcheck"), control.value().attr("maxlength"));
        let id = Some(attr("id").to_owned()).filter(|id| !id.is_empty());
        match positions.get(&path) {
            Some(&at) => merge(&mut fields[at], kind, rules, attr("title"), id, shown),
            None => {
                positions.insert(path.clone(), fields.len());
                fields.push(Field {
                    path,
                    kind,
                    rules,
                    hint: attr("title").to_owned(),
                    ids: id.into_iter().collect(),
                    repeats,
                    shown,
                });
            }
        }
    }
    Ok(fields)
}

fn quoted(script: &str, key: &str) -> Option<String> {
    let rest = script.split(key).nth(1)?.trim_start().strip_prefix('\'')?;
    Some(rest.split('\'').next()?.to_owned())
}

/// 同じ場所を指す入力欄（ラジオボタンの組や、隠し欄と組のチェックボックス）を 1 つにまとめる。
fn merge(
    field: &mut Field,
    kind: Kind,
    rules: Rules,
    hint: &str,
    id: Option<String>,
    shown: Vec<String>,
) {
    match (&mut field.kind, kind) {
        (Kind::Choice(choices), Kind::Choice(more)) => {
            for choice in more {
                if !choices.contains(&choice) {
                    choices.push(choice);
                }
            }
        }
        (current @ Kind::Hidden, Kind::Choice(mut choices)) => {
            // 選ばれていないときの値（「否」など）は、組になった隠し欄だけが持っている。
            for value in field.shown.iter().filter(|v| !v.is_empty()) {
                if !choices.contains(value) {
                    choices.push(value.clone());
                }
            }
            *current = Kind::Choice(choices);
        }
        (current @ (Kind::Hidden | Kind::Text), other) if other != Kind::Hidden => {
            *current = other;
        }
        _ => {}
    }
    field.rules.required |= rules.required;
    field.rules.conditional |= rules.conditional;
    field.rules.charset = field.rules.charset.or(rules.charset);
    field.rules.fixed_len = field.rules.fixed_len.or(rules.fixed_len);
    field.rules.max_len = field.rules.max_len.or(rules.max_len);
    if field.hint.is_empty() {
        field.hint = hint.to_owned();
    }
    field.ids.extend(id);
    field.shown.extend(shown);
}

fn control_path(control: &ElementRef) -> Result<Option<(String, Vec<String>)>> {
    let Some(name) = control.value().attr("name") else {
        return Ok(None);
    };
    // 元のソフトは保存時（`Utility.HtmlToXml` 0x46848c）に、名前をもう一度復号する。
    let name: String = url_decode(name)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if !name.starts_with('/') {
        return Ok(None);
    }
    let repeats = name
        .match_indices(']')
        .map(|(at, _)| canonical(&name[..=at]))
        .collect::<Result<_>>()?;
    Ok(Some((canonical(&name)?, repeats)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 入力欄を取り出してまとめる() {
        let html = r#"<form><INPUT type="radio" name="/a/b" value="有" checked>
            <INPUT type="radio" name="/a/b" value="無" valcheck="m,k">
            <select name="%2Fa%2Fc[1]"><option value="x">X</option><option value="y" selected>Y</option></select>
            <textarea name="/a/d" title="全角で入力" valcheck="z">本文</textarea>
            <input type="text" style="display: none" name="/a/f" value="否"><input type="checkbox" name="/a/f" value="要">
            <input type="checkbox" name="/a/g" value="否" onclick="setCheckVal(this, {on:'要', off:'否'});">
            <input type="hidden" name="/a/h" value="固定">
            <input type="button" name="/a/e" value="押す"><input name="other"></form>"#;
        let fields = extract_fields(html).unwrap();
        assert_eq!(fields.len(), 6);
        let choices = |i: usize| match &fields[i].kind {
            Kind::Choice(c) => c.join(","),
            other => format!("{other:?}"),
        };
        assert_eq!(
            [choices(3), choices(4), choices(5)],
            ["要,否", "要,否", "Hidden"]
        );
        assert_eq!(fields[0].kind, Kind::Choice(vec!["有".into(), "無".into()]));
        assert!(fields[0].rules.required);
        assert_eq!(fields[0].shown, ["有"]);
        assert_eq!(
            (fields[1].path.as_str(), fields[1].shown[0].as_str()),
            ("/a/c", "y")
        );
        assert_eq!(
            (fields[2].hint.as_str(), fields[2].shown[0].as_str()),
            ("全角で入力", "本文")
        );
    }

    #[test]
    fn 選択欄の値の書き方の違いを読み分ける() {
        let html = r#"<form>
            <select name="/a/b"><option>甲</option><option selected>乙</option></select>
            <input type="checkbox" name="/a/c" value="済"><input type="checkbox" name="/a/d" value="済" checked>
            <input type="hidden" name="/a/e" value=""><input type="text" name="/a/e" value="値" maxlength="5" title="説明">
            <input name="/a/f[2]/g[1]" value="繰り返し"></form>"#;
        let fields = extract_fields(html).unwrap();
        let found: Vec<_> = fields
            .iter()
            .map(|f| (&*f.path, f.kind.clone(), f.shown.join(",")))
            .collect();
        let choice = |values: &[&str]| Kind::Choice(values.iter().map(|v| (*v).into()).collect());
        assert_eq!(
            found,
            [
                ("/a/b", choice(&["甲", "乙"]), "乙".to_owned()),
                ("/a/c", choice(&["済"]), String::new()),
                ("/a/d", choice(&["済"]), "済".to_owned()),
                ("/a/e", Kind::Text, ",値".to_owned()),
                ("/a/f[2]/g", Kind::Text, "繰り返し".to_owned()),
            ]
        );
        assert_eq!(
            (fields[3].rules.max_len, &*fields[3].hint),
            (Some(5), "説明")
        );
        assert_eq!(fields[4].repeats, ["/a/f[2]", "/a/f[2]/g"]);
    }
}
