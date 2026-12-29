//! LLM に渡す機能の一覧と、その実行。会話アプリからも外部の AI からも同じものを使う。

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use chrono::Local;
use serde_json::{Value, json};

use crate::catalog::{Catalog, Example, OfficeKind, Offices, Procedure, examples};
use crate::draft::{self, Addition, Checked, Request, is_office_field, is_protected};
use crate::error::{Error, Result};
use crate::export_reader;
use crate::form::{Field, Form, FormLibrary, Kind, generic, parse_path};
use crate::install::Install;

const SEARCH_LIMIT: usize = 25;
const OFFICE_LIMIT: usize = 40;
/// 一度に返す欄の一覧の上限。大きな様式は section で絞って読む。
const FORM_TEXT_LIMIT: usize = 24_000;

pub const IMPORT_STEPS: [&str; 5] = [
    "申請用総合ソフトを開き、メニューの「ファイル」から「データの取り込み」を選びます。",
    "①で「申請データ一式」を選び、②の「参照」で下書きファイルを指定します。",
    "③の「データの取り込み」を押し、確認の画面で「OK」を押します。",
    "一覧に増えた「作成中」の行を選んで「編集」を開き、内容をすべて見直します。",
    "正しければ「完了」を押します。添付・署名・送信・納付は、続けてご自身で行ってください。",
];

/// 下書きの保存先。
pub fn drafts_dir() -> Result<PathBuf> {
    Ok(dirs::document_dir()
        .ok_or_else(|| Error::msg("ドキュメントフォルダーが分かりません"))?
        .join("申請ブリッジ")
        .join("下書き"))
}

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

pub fn how_to_import() -> String {
    let mut out = String::from("取り込みの手順（本人が操作します）:\n");
    for (index, step) in IMPORT_STEPS.iter().enumerate() {
        let _ = writeln!(out, "{}. {step}", index + 1);
    }
    out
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

fn text<'a>(args: &'a Value, key: &str) -> &'a str {
    args.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn flag(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or_default()
}

fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    match text(args, key) {
        "" => Err(Error::msg(format!("{key} を指定してください"))),
        value => Ok(value),
    }
}

fn parse_request(args: &Value) -> Result<Request> {
    let list = |key: &str| -> Result<Vec<Value>> {
        match args.get(key) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(Value::Array(items)) => Ok(items.clone()),
            Some(_) => Err(Error::msg(format!("{key} は配列で指定してください"))),
        }
    };
    let mut request = Request {
        procedure_id: required(args, "procedure_id")?.to_owned(),
        title: text(args, "title").to_owned(),
        payer_kana: text(args, "payer_kana").to_owned(),
        office_code: text(args, "office_code").to_owned(),
        service_center_code: text(args, "service_center_code").to_owned(),
        ..Request::default()
    };
    for item in list("add")? {
        request.add.push(Addition {
            path: required(&item, "path")?.to_owned(),
            like: text(&item, "like").to_owned(),
        });
    }
    for item in list("values")? {
        let value = item
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::msg("values の value は文字列で指定してください"))?;
        request
            .values
            .push((required(&item, "path")?.to_owned(), value.to_owned()));
    }
    for item in list("remove")? {
        let path = item
            .as_str()
            .ok_or_else(|| Error::msg("remove は文字列の配列で指定してください"))?;
        request.remove.push(path.to_owned());
    }
    Ok(request)
}

/// MCP の `tools/list` に載せる説明。
pub fn definitions() -> Value {
    let string = |description: &str| json!({"type": "string", "description": description});
    let draft_properties = json!({
        "procedure_id": string("様式の ID（HM で始まる 15 文字）"),
        "title": string("件名。申請用総合ソフトの一覧に出る名前。30 文字以内"),
        "payer_kana": string("納付用の氏名または法人団体名（カナ、24 文字以内）。手数料や登録免許税の電子納付に使う。不要な手続なら空"),
        "office_code": string("提出先の登記所コード 4 桁（find_office で調べる）"),
        "service_center_code": string("証明書を証明サービスセンターで受け取るときだけ、そのコード 6 桁"),
        "add": {
            "type": "array",
            "description": "繰り返し欄（物件・権利者など）を増やす。values より先に処理される",
            "items": {
                "type": "object",
                "properties": {
                    "path": string("増やす欄の場所"),
                    "like": string("物件の種類。get_form の like に出ているもの")
                },
                "required": ["path"]
            }
        },
        "values": {
            "type": "array",
            "description": "書き込む値。全角・半角は自動でそろう。空文字を書くとその欄を空にする",
            "items": {
                "type": "object",
                "properties": {
                    "path": string("欄の場所。get_form に出た表記どおり。例: /登記申請書/申請書情報/申請物件[2]/通数"),
                    "value": string("書き込む値")
                },
                "required": ["path", "value"]
            }
        },
        "remove": {
            "type": "array",
            "description": "不要な繰り返し欄を消す。values の後に処理され、番号は消す前のもので指定する",
            "items": {"type": "string"}
        }
    });
    let mut create_properties = draft_properties.clone();
    create_properties["allow_incomplete"] = json!({
        "type": "boolean",
        "description": "必須の欄が空のまま作るとき true。本人が後で編集画面で埋めると了承した場合だけ"
    });
    let tool = |name: &str,
                description: &str,
                properties: Value,
                required: Value,
                read_only: bool| {
        json!({
            "name": name,
            "description": description,
            "inputSchema": {"type": "object", "properties": properties, "required": required},
            "annotations": {"readOnlyHint": read_only, "destructiveHint": false, "openWorldHint": false}
        })
    };
    json!([
        tool(
            "list_categories",
            "申請用総合ソフトで扱える手続の分類と件数を一覧にする。",
            json!({}),
            json!([]),
            true
        ),
        tool(
            "search_procedures",
            "手続（様式）を言葉で探す。正式な手続名に近い言葉を空白で区切って渡すと見つかりやすい（例: 所有権の移転 相続、登記事項証明書 会社、役員 変更 会社用）。",
            json!({"query": string("検索する言葉。空なら全件")}),
            json!(["query"]),
            true
        ),
        tool(
            "get_form",
            "様式の入力欄を調べる。欄の場所・必須かどうか・文字種・選択肢・ひな形の値が分かる。下書きを作る前に必ず使う。",
            json!({"procedure_id": string("様式の ID"), "section": string("見出しや欄の名前の一部。大きな様式で絞り込むとき")}),
            json!(["procedure_id"]),
            true
        ),
        tool(
            "writing_examples",
            "商業・法人登記の「登記すべき事項」の公式の記載例を探す。",
            json!({"query": string("題名に含まれる言葉（例: 役員変更、本店移転）。空なら題名の一覧")}),
            json!([]),
            true
        ),
        tool(
            "find_office",
            "登記所（法務局）や証明サービスセンターのコードを名前で探す。住所からの管轄判定はできない。",
            json!({"query": string("都道府県名や法務局名の一部"), "kind": {"type": "string", "enum": OfficeKind::ALL.iter().map(|k| k.3).chain(["証明サービスセンター"]).collect::<Vec<_>>()}}),
            json!(["query", "kind"]),
            true
        ),
        tool(
            "check_draft",
            "下書きの内容を、申請用総合ソフトの本物の入力画面の決まりで点検する。ファイルは作らない。",
            draft_properties,
            json!(["procedure_id", "title"]),
            true
        ),
        tool(
            "create_draft",
            "申請用総合ソフトに取り込める下書きファイルを作る。申請・送信・署名・納付はしない。本人が内容に同意してから使う。",
            create_properties,
            json!(["procedure_id", "title"]),
            false
        ),
        tool(
            "read_export",
            "申請用総合ソフトの「データの書き出し」で本人が作った ZIP を読み、申請の状況や内容を調べる。",
            json!({"path": string("ZIP ファイルの場所"), "number": {"type": "integer", "description": "中身を読む申請の番号（1 から）"}}),
            json!(["path"]),
            true
        ),
        tool(
            "how_to_import",
            "下書きを申請用総合ソフトへ取り込む手順を返す。",
            json!({}),
            json!([]),
            true
        )
    ])
}
