//! 機能の名前・説明・引数の定義と、受け取った引数の読み取り。

use serde_json::{Value, json};

use crate::draft::{Addition, Request};
use crate::error::{Error, Result};
use crate::offices::OfficeKind;
use crate::rules::case_info::{PAYER_MAX, TITLE_MAX};

pub(super) fn text<'a>(args: &'a Value, key: &str) -> &'a str {
    args.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub(super) fn flag(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or_default()
}

pub(super) fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    match text(args, key) {
        "" => Err(Error::msg(format!("{key} を指定してください"))),
        value => Ok(value),
    }
}

pub(super) fn parse_request(args: &Value) -> Result<Request> {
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
        "title": string(&format!("件名。申請用総合ソフトの一覧に出る名前。{TITLE_MAX} 文字以内")),
        "payer_kana": string(&format!("納付用の氏名または法人団体名（カナ、{PAYER_MAX} 文字以内）。手数料や登録免許税の電子納付に使う。不要な手続なら空")),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 説明に載せた引数をすべて読み取る() {
        let args = json!({
            "procedure_id": "HM0500000100001",
            "title": "見本",
            "payer_kana": "ホウムタロウ",
            "office_code": "0100",
            "service_center_code": "010001",
            "add": [{"path": "/甲/乙", "like": "土地"}, {"path": "/甲/丙"}],
            "values": [{"path": "/甲/乙[2]", "value": ""}],
            "remove": ["/甲/丁"]
        });
        let definitions = definitions();
        let check = definitions
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "check_draft")
            .unwrap();
        let names = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(names(&check["inputSchema"]["properties"]), names(&args));

        let request = parse_request(&args).unwrap();
        assert_eq!(request.procedure_id, "HM0500000100001");
        assert_eq!(request.title, "見本");
        assert_eq!(request.payer_kana, "ホウムタロウ");
        assert_eq!(request.office_code, "0100");
        assert_eq!(request.service_center_code, "010001");
        let add: Vec<_> = request.add.iter().map(|a| (&*a.path, &*a.like)).collect();
        assert_eq!(add, [("/甲/乙", "土地"), ("/甲/丙", "")]);
        assert_eq!(request.values, [("/甲/乙[2]".to_owned(), String::new())]);
        assert_eq!(request.remove, ["/甲/丁"]);
    }

    #[test]
    fn 省いた引数と_null_は空として扱う() {
        let request =
            parse_request(&json!({"procedure_id": "ID", "add": null, "title": null})).unwrap();
        assert_eq!(request.title, "");
        assert!(request.add.is_empty() && request.values.is_empty() && request.remove.is_empty());
        assert!(!flag(&json!({}), "allow_incomplete"));
        assert!(flag(&json!({"allow_incomplete": true}), "allow_incomplete"));
    }

    #[test]
    fn 形の違う引数は理由を添えて断る() {
        for (args, expected) in [
            (json!({}), "procedure_id を指定してください"),
            (
                json!({"procedure_id": ""}),
                "procedure_id を指定してください",
            ),
            (
                json!({"procedure_id": "ID", "add": 1}),
                "add は配列で指定してください",
            ),
            (
                json!({"procedure_id": "ID", "add": [{}]}),
                "path を指定してください",
            ),
            (
                json!({"procedure_id": "ID", "values": [{"path": "/甲", "value": 1}]}),
                "values の value は文字列で指定してください",
            ),
            (
                json!({"procedure_id": "ID", "values": [{"value": "値"}]}),
                "path を指定してください",
            ),
            (
                json!({"procedure_id": "ID", "remove": [1]}),
                "remove は文字列の配列で指定してください",
            ),
        ] {
            let error = parse_request(&args).unwrap_err().to_string();
            assert_eq!(error, expected, "{args}");
        }
    }
}
