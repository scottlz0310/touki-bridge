//! LLM に渡す機能の一覧と、その実行。会話アプリからも外部の AI からも同じものを使う。

mod schema;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use chrono::Local;
use serde_json::Value;

pub use schema::definitions;
use schema::{flag, parse_request, required, text};

use crate::catalog::{Catalog, Example, OfficeKind, Offices, Procedure, examples};
use crate::draft::{self, Checked, is_office_field};
use crate::error::{Error, Result};
use crate::export_reader;
use crate::form::access::{is_protected, repeat_paths};
use crate::form::{Field, Form, FormLibrary, Kind, parse_path};
use crate::import_guide::how_to_import;
use crate::install::Install;

const SEARCH_LIMIT: usize = 25;
const OFFICE_LIMIT: usize = 40;
/// 一度に返す欄の一覧の上限。大きな様式は section で絞って読む。
const FORM_TEXT_LIMIT: usize = 24_000;

pub struct Bridge {
    library: FormLibrary,
    catalog: Catalog,
    offices: Offices,
    examples: Vec<Example>,
    drafts: PathBuf,
}

impl Bridge {
    pub fn new(install: Install, drafts: PathBuf) -> Result<Self> {
        Ok(Self {
            catalog: Catalog::load(&install)?,
            offices: Offices::load(&install)?,
            examples: examples(&install)?,
            library: FormLibrary::new(install)?,
            drafts,
        })
    }

    pub fn call(&self, name: &str, args: &Value) -> Result<String> {
        match name {
            "list_categories" => Ok(self.list_categories()),
            "search_procedures" => Ok(self.search(text(args, "query"))),
            "get_form" => self.get_form(required(args, "procedure_id")?, text(args, "section")),
            "writing_examples" => Ok(self.writing_examples(text(args, "query"))),
            "find_office" => self.find_office(args),
            "check_draft" => Ok(report(&self.check(args)?)),
            "create_draft" => self.create(args),
            "read_export" => read_export(args),
            "how_to_import" => Ok(how_to_import()),
            _ => Err(Error::msg(format!("{name} という機能はありません"))),
        }
    }

    fn list_categories(&self) -> String {
        let mut rows: Vec<(String, usize)> = Vec::new();
        for procedure in &self.catalog.procedures {
            let label = procedure.categories.join(" > ");
            match rows.iter_mut().find(|(l, _)| *l == label) {
                Some((_, count)) => *count += 1,
                None => rows.push((label, 1)),
            }
        }
        let mut out = format!("様式の公開日: {}\n", self.catalog.release);
        for (label, count) in rows {
            let _ = writeln!(out, "- {label}（{count}件）");
        }
        out
    }

    fn search(&self, query: &str) -> String {
        let found = self.catalog.search(query);
        if found.is_empty() {
            return "見つかりませんでした。別の言葉（正式な手続名に近い言葉）で試すか、list_categories で分類を確認してください。".to_owned();
        }
        let mut out = format!("{}件", found.len());
        if found.len() > SEARCH_LIMIT {
            let _ = write!(out, "（上位{SEARCH_LIMIT}件を表示）");
        }
        out.push('\n');
        for procedure in found.iter().take(SEARCH_LIMIT) {
            let _ = writeln!(
                out,
                "- {} {}［{}］",
                procedure.id,
                procedure.name,
                procedure.categories.join(" > ")
            );
        }
        out
    }

    fn get_form(&self, id: &str, section: &str) -> Result<String> {
        let procedure = self.catalog.get(id)?;
        let form = self.library.load(id)?;
        let mut out = format!(
            "{} {}\n分類: {}\n",
            form.id,
            procedure.name,
            procedure.categories.join(" > ")
        );
        for note in notes_for(procedure) {
            let _ = writeln!(out, "注意: {note}");
        }
        match draft::office_kind(&form) {
            Some(kind) => {
                let _ = writeln!(
                    out,
                    "登記所: office_code で指定（find_office の kind は「{}」）",
                    kind.label()
                );
            }
            None => out.push_str("登記所: 選ぶ欄なし（office_code は指定しない）\n"),
        }
        self.describe_repeats(&form, &mut out)?;
        describe_fields(&form, section, &mut out)?;
        Ok(out)
    }

    fn describe_repeats(&self, form: &Form, out: &mut String) -> Result<()> {
        let lines = repeat_paths(form)?;
        if lines.is_empty() {
            return Ok(());
        }
        out.push_str(
            "\n増やせる欄（add に path を指定するたびに 1 つ増え、2 つ目は [2] で指す）:\n",
        );
        for line in lines {
            let kinds: Vec<&str> = form
                .family
                .samples
                .iter()
                .filter(|s| s.path == line)
                .map(|s| s.label.as_str())
                .collect();
            let suffix = if kinds.len() < 2 {
                String::new()
            } else {
                format!("（like: {}）", kinds.join(" / "))
            };
            let _ = writeln!(out, "- {line}{suffix}");
        }
        Ok(())
    }

    fn writing_examples(&self, query: &str) -> String {
        let hits: Vec<&Example> = self
            .examples
            .iter()
            .filter(|e| {
                query
                    .split_whitespace()
                    .all(|w| e.title.contains(w) || e.group.contains(w))
            })
            .collect();
        match hits.as_slice() {
            [] => format!(
                "該当する記載例はありません。題名の一覧:\n{}",
                titles(&self.examples.iter().collect::<Vec<_>>())
            ),
            few if few.len() <= 3 => few
                .iter()
                .map(|e| format!("■{}：{}\n{}\n", e.group, e.title, e.body))
                .collect(),
            many => format!(
                "{}件あります。題名に近い言葉で絞ってください。\n{}",
                many.len(),
                titles(many)
            ),
        }
    }

    fn find_office(&self, args: &Value) -> Result<String> {
        let query = text(args, "query");
        let label = text(args, "kind");
        let hit = |prefecture: &str, name: &str, code: &str| {
            query
                .split_whitespace()
                .all(|w| prefecture.contains(w) || name.contains(w) || code == w)
        };
        let mut rows: Vec<String> = if label == "証明サービスセンター" {
            self.offices
                .centers
                .iter()
                .filter(|c| hit(&c.prefecture, &c.name, &c.code))
                .map(|c| {
                    format!(
                        "- service_center_code={} {} {}（受け持ち登記所 {}）",
                        c.code, c.prefecture, c.name, c.office_code
                    )
                })
                .collect()
        } else {
            let kind = OfficeKind::from_label(label).ok_or_else(|| {
                Error::msg(format!(
                    "kind は {} / 証明サービスセンター のどれかです",
                    OfficeKind::ALL.map(|k| k.3).join(" / ")
                ))
            })?;
            self.offices
                .list(kind)
                .iter()
                .filter(|o| hit(&o.prefecture, &o.name, &o.code))
                .map(|o| format!("- office_code={} {} {}", o.code, o.prefecture, o.name))
                .collect()
        };
        let total = rows.len();
        rows.truncate(OFFICE_LIMIT);
        Ok(match total {
            0 => "見つかりませんでした。都道府県名か、法務局名の一部で探してください。市区町村名から管轄は分かりません。管轄は法務局のホームページで本人に確認してもらってください。".to_owned(),
            n => format!("{n}件\n{}", rows.join("\n")),
        })
    }

    fn check(&self, args: &Value) -> Result<Checked> {
        let request = parse_request(args)?;
        draft::check(&self.library, &self.catalog, &self.offices, &request)
    }

    fn create(&self, args: &Value) -> Result<String> {
        let checked = self.check(args)?;
        let body = report(&checked);
        if !checked.errors.is_empty() {
            return Err(Error::msg(format!("下書きはまだ作っていません。\n{body}")));
        }
        if !checked.is_complete() && !flag(args, "allow_incomplete") {
            return Err(Error::msg(format!(
                "必須の欄が空なので、下書きはまだ作っていません。本人に確認して埋めるか、本人が後で編集画面で埋めると了承した場合だけ allow_incomplete を true にしてください。\n{body}"
            )));
        }
        let path = checked.save(&self.drafts, Local::now())?;
        Ok(format!(
            "下書きを作りました（まだ申請も送信もされていません）。\nファイル: {}\n\n{body}\n{}",
            path.display(),
            how_to_import()
        ))
    }
}

fn titles(examples: &[&Example]) -> String {
    examples
        .iter()
        .map(|e| format!("- {}：{}\n", e.group, e.title))
        .collect()
}

fn notes_for(procedure: &Procedure) -> Vec<&'static str> {
    let label = format!("{} {}", procedure.name, procedure.categories.concat());
    let mut notes = Vec::new();
    if procedure.is_withdrawal() {
        notes.push("取下書はこのアプリでは作れません。申請用総合ソフトの一覧で元の申請を選び、「取下」から作成します");
    }
    if label.contains("同時申請") {
        notes.push("同時に申請するもう一方の書類は下書きに含まれません。取り込んだ後に申請用総合ソフトで作成します");
    }
    if label.contains("書面申請") || label.contains("書面嘱託") {
        notes.push("印刷して登記所へ提出する様式です。オンラインでは申請が完了しません");
    }
    if label.contains("事前提出") {
        notes.push("登記事項だけを先に出す様式です。申請書は別に提出する必要があります");
    }
    notes
}

fn describe_fields(form: &Form, section: &str, out: &mut String) -> Result<()> {
    let mut body = String::new();
    let mut sections: Vec<String> = Vec::new();
    let mut current = String::new();
    for field in &form.fields {
        let steps = parse_path(&field.path)?;
        if is_protected(&steps)
            || is_office_field(field)
            || field.kind == Kind::Hidden
            || field.path.ends_with("/管轄登記所/管轄登記所名")
        {
            continue;
        }
        let (parent, name) = field.path.rsplit_once('/').unwrap_or_default();
        if !sections.iter().any(|s| s == parent) {
            sections.push(parent.to_owned());
        }
        if !field.path.contains(section) {
            continue;
        }
        if parent != current {
            let _ = writeln!(body, "\n{parent}/");
            current = parent.to_owned();
        }
        let _ = writeln!(body, "  {name}{}", describe(field));
    }
    if body.is_empty() {
        return Err(Error::msg(format!(
            "「{section}」を含む欄はありません。見出し:\n{}",
            sections.join("\n")
        )));
    }
    if body.len() > FORM_TEXT_LIMIT {
        let _ = write!(
            out,
            "\n欄が多いため見出しだけを示します。section に見出しの一部を指定して、必要な部分を読んでください。\n{}\n",
            sections.join("\n")
        );
        return Ok(());
    }
    out.push_str("\n欄（path は見出し＋欄の名前。【 】は決まり、「 」は今入っている値）:\n");
    out.push_str(&body);
    Ok(())
}

fn describe(field: &Field) -> String {
    let mut out = String::new();
    let rules = field.rules.describe();
    if !rules.is_empty() {
        let _ = write!(out, "【{rules}】");
    }
    if let Some(value) = field.shown.iter().find(|v| !v.trim().is_empty()) {
        let _ = write!(out, "「{}」", value.trim());
    }
    if let Kind::Choice(choices) = &field.kind {
        let _ = write!(out, " 選択: {}", choices.join(" / "));
    }
    if field.path.ends_with("/管轄登記所/管轄登記所コード") {
        out.push_str(" ※提出先と違う登記所が管轄のときだけ書く。空なら提出先と同じになり、登記所名も自動で入る");
        return out;
    }
    // 文字種だけの説明は決まりと重なるので省く。
    let hint = field.hint.trim();
    if !hint.is_empty() && hint.chars().count() > 20 {
        let _ = write!(out, " ※{hint}");
    }
    out
}

fn report(checked: &Checked) -> String {
    let mut out = format!(
        "手続: {} {}\n件名: {}\n",
        checked.form_id, checked.procedure_name, checked.title
    );
    if !checked.office_name.is_empty() {
        let _ = writeln!(out, "提出先: {}", checked.office_name);
    }
    let mut list = |title: &str, items: &[String]| {
        if !items.is_empty() {
            let _ = writeln!(out, "\n{title}");
            for item in items {
                let _ = writeln!(out, "- {item}");
            }
        }
    };
    list(
        "■直す必要がある点（直すまで下書きは作れません）",
        &checked.errors,
    );
    list("■必須なのに空の欄", &checked.missing);
    list(
        "■条件によって必要になる空の欄（当てはまるか確認）",
        &checked.conditional,
    );
    let untouched: Vec<String> = checked
        .untouched
        .iter()
        .map(|(path, value)| format!("{path} =「{value}」"))
        .collect();
    list(
        "■ひな形の値のままの欄（見本の文が残っていないか確認。不要なら空の値を書く）",
        &untouched,
    );
    list("■お知らせ", &checked.notes);
    if checked.is_complete() {
        out.push_str("\n入力の形式に問題はありません。内容の正しさは本人の確認が必要です。\n");
    }
    out
}

fn read_export(args: &Value) -> Result<String> {
    let cases = export_reader::read(Path::new(required(args, "path")?))?;
    let number = args.get("number").and_then(Value::as_u64);
    if cases.is_empty() {
        return Ok("申請データは入っていません。".to_owned());
    }
    let mut out = format!("{}件の申請データ\n", cases.len());
    for (index, case) in cases.iter().enumerate() {
        let selected = number == Some(index as u64 + 1);
        if number.is_some() && !selected {
            continue;
        }
        let _ = writeln!(
            out,
            "\n[{}] {}\n  手続: {} {}\n  状況: {} / 申請番号: {} / 提出先: {}\n  最終更新: {} / 到達: {}",
            index + 1,
            case.title,
            case.procedure_id,
            case.procedure_name,
            case.status,
            or_dash(&case.application_number),
            or_dash(&case.office),
            case.updated,
            or_dash(&case.arrived),
        );
        if selected || cases.len() == 1 {
            for (path, value) in &case.values {
                let _ = writeln!(out, "  {path} =「{value}」");
            }
            for file in &case.other_files {
                let _ = writeln!(out, "  同梱ファイル: {file}");
            }
        }
    }
    if number.is_none() && cases.len() > 1 {
        out.push_str("\n中身を読むには number に番号を指定してください。\n");
    }
    Ok(out)
}

fn or_dash(text: &str) -> &str {
    if text.is_empty() { "なし" } else { text }
}
