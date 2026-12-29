//! 申請用総合ソフトが書き出した ZIP（と、このアプリが作った下書き）の中身を読む。

use std::path::Path;

use crate::archive::Archive;
use crate::error::{Error, IoContext, Result};
use crate::form::access::is_protected;
use crate::form::parse_path;
use crate::xml::{Document, Element};

pub struct Case {
    draft: bool,
    pub title: String,
    pub procedure_id: String,
    pub procedure_name: String,
    pub application_number: String,
    pub status: String,
    pub updated: String,
    pub arrived: String,
    pub office: String,
    /// 値の入っている欄だけ。
    pub values: Vec<(String, String)>,
    /// 申請書・一覧情報以外に入っているファイルの名前。
    pub other_files: Vec<String>,
}

/// 元のソフトの処理状況の番号と名前（`ShoriJokyoKubun`）。
const STATUS: [(&str, &str); 25] = [
    ("1", "作成中"),
    ("2", "作成済み"),
    ("3", "未送信"),
    ("4", "添付済み"),
    ("5", "署名済み"),
    ("10", "送信エラー（ウィルス）"),
    ("11", "送信エラー（容量）"),
    ("12", "その他エラー"),
    ("20", "到達待ち"),
    ("21", "意思確認中"),
    ("22", "到達・受付待ち"),
    ("23", "到達・受付待ち"),
    ("30", "受付完了"),
    ("31", "審査中"),
    ("32", "処理中"),
    ("33", "取下中"),
    ("40", "審査中（補正待ち）"),
    ("41", "審査中（補正中）"),
    ("42", "審査中（補正済み）"),
    ("49", "審査完了（却下）"),
    ("50", "審査終了"),
    ("51", "手続終了"),
    ("52", "取下完了"),
    ("53", "中止／却下"),
    ("54", "失効"),
];

pub fn read(path: &Path) -> Result<Vec<Case>> {
    let bytes = std::fs::read(path).context(format!("{} を開けません", path.display()))?;
    parse(&bytes)
}

pub(crate) fn read_draft(path: &Path) -> Result<Case> {
    let cases = read(path)?;
    match <[Case; 1]>::try_from(cases) {
        Ok([case]) if case.draft => Ok(case),
        _ => Err(Error::msg(
            "申請番号のない作成中の案件が 1 件だけ入った ZIP を選んでください",
        )),
    }
}

pub fn parse(bytes: &[u8]) -> Result<Vec<Case>> {
    let outer = Archive::read(bytes, "書き出しファイル")?;
    if outer.get("export.xml").is_none() {
        return Err(Error::msg(
            "申請用総合ソフトの「データの書き出し」で作ったファイルではないようです",
        ));
    }
    let export = Document::parse(&outer.text("export.xml")?)?;
    let kind = export.root.child("データ種類").map(Element::text);
    if kind.as_deref() != Some("申請データ") {
        return Err(Error::msg(
            "「申請データ一式」の書き出しファイルではありません",
        ));
    }
    export
        .root
        .elements()
        .filter(|e| e.name == "申請データ")
        .map(|entry| {
            let name = entry
                .child("ファイル名")
                .map(Element::text)
                .unwrap_or_default();
            let data = outer
                .get(&name)
                .ok_or_else(|| Error::msg(format!("書き出しファイルの中に {name} がありません")))?;
            read_case(&Archive::read(data, &name)?, entry)
        })
        .collect()
}

fn unique_child<'a>(parent: &'a Element, name: &str) -> Option<&'a Element> {
    let mut matches = parent.elements().filter(|e| e.name == name);
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn has_value(parent: &Element, name: &str, expected: &str) -> bool {
    unique_child(parent, name).is_some_and(|e| e.is_leaf() && e.text() == expected)
}

fn read_case(archive: &Archive, entry: &Element) -> Result<Case> {
    let info = Document::parse(&archive.text("info.xml")?)?;
    let get = |name: &str| info.root.find(name).map(Element::text).unwrap_or_default();
    let procedure_id = get("TetsuzukiID");
    let main = format!("署名・送信/{procedure_id}.xml");
    let form = Document::parse(&archive.text(&main)?)?;
    let mut values = Vec::new();
    collect(&form.root, String::new(), &mut values);
    values.retain(|(path, _)| parse_path(path).is_ok_and(|s| !is_protected(&s)));
    let status = get("ShoriJokyoKubun");
    let known = ["info.xml", main.as_str(), "署名・送信/index.rdf"];
    let xsl = format!("署名・送信/{procedure_id}.xsl");
    Ok(Case {
        draft: has_value(entry, "申請番号", "")
            && unique_child(&info.root, "ShinseiAnken").is_some_and(|case| {
                has_value(case, "ShinseiBango", "") && has_value(case, "ShoriJokyoKubun", "1")
            }),
        title: get("Kemmei"),
        procedure_name: form
            .root
            .find("手続名称")
            .map(Element::text)
            .unwrap_or_default(),
        application_number: get("ShinseiBango"),
        status: STATUS.iter().find(|(code, _)| *code == status).map_or_else(
            || format!("不明（{status}）"),
            |(_, name)| (*name).to_owned(),
        ),
        updated: get("SaishuKoshinNichiji"),
        arrived: get("TotatsuNichiji"),
        office: get("ShinseisakiTokishoMeisho"),
        values,
        other_files: archive
            .entries
            .iter()
            .map(|(name, _)| name.clone())
            .filter(|name| !known.contains(&name.as_str()) && *name != xsl)
            .collect(),
        procedure_id,
    })
}

fn collect(element: &Element, path: String, out: &mut Vec<(String, String)>) {
    let path = format!("{path}/{}", element.name);
    if element.is_leaf() {
        let text = element.text();
        if !text.trim().is_empty() {
            out.push((path, text));
        }
        return;
    }
    let mut seen: Vec<(&str, usize)> = Vec::new();
    for child in element.elements() {
        let index = match seen.iter_mut().find(|(n, _)| *n == child.name) {
            Some((_, count)) => {
                *count += 1;
                *count
            }
            None => {
                seen.push((&child.name, 1));
                1
            }
        };
        let before = out.len();
        collect(child, path.clone(), out);
        if index > 1 {
            let plain = format!("{path}/{}", child.name);
            for (p, _) in &mut out[before..] {
                *p = format!("{plain}[{index}]{}", &p[plain.len()..]);
            }
        }
    }
}
