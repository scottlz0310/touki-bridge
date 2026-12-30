//! 最小の様式と登記所データを使う点検。申請用総合ソフトが無い PC でも動く。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::{DateTime, Local, NaiveDate, TimeZone};
use serde_json::json;
use touki_bridge::archive::{self, Archive};
use touki_bridge::catalog::Catalog;
use touki_bridge::draft::{self, Addition, Checked, Request};
use touki_bridge::form::FormLibrary;
use touki_bridge::install::Install;
use touki_bridge::offices::{OfficeKind, Offices};
use touki_bridge::tools::Bridge;
use touki_bridge::xml::{Document, Element};

/// 物件ごとに請求の種類と管轄を選べる証明書請求。元のソフトと同じ ID で特別扱いされる。
const CERTIFICATE: &str = "HM0500000100001";
/// 登記所を選ぶ欄のない様式。
const NO_OFFICE: &str = "HM0600000100001";
/// 入力規則や画面への出方が違う欄を並べた様式。
const VARIED: &str = "HM0700000100001";
/// 単独では下書きを作れない様式。
const WITHDRAWAL: &str = "HM0800000100001";
const ITEM: &str = "/登記申請書/申請書情報/申請物件";

const CERTIFICATE_XML: &str = "<登記申請書><申請書情報>\
    <申請人情報><氏名></氏名></申請人情報>\
    <宛先登記所><登記所コード></登記所コード><宛先登記所名></宛先登記所名></宛先登記所>\
    <受取場所><区分></区分><名称></名称><コード></コード></受取場所>\
    <申請物件><請求種類>登記事項</請求種類>\
    <管轄登記所><管轄登記所コード></管轄登記所コード><管轄登記所名></管轄登記所名><管轄情報識別></管轄情報識別></管轄登記所>\
    </申請物件></申請書情報>\
    <制御情報><提出先情報識別>01</提出先情報識別><操作制御>オンライン</操作制御></制御情報>\
    </登記申請書>";
const NO_OFFICE_XML: &str = "<申請書><本文><氏名></氏名></本文></申請書>";

const VARIED_XML: &str = "<申請書><本文><必須></必須><条件></条件><見本>見本の値</見本><数量></数量>\
    <区分>甲</区分><要否>要</要否><固定>決まり</固定><非表示></非表示><自由></自由>\
    <明細><内容></内容></明細></本文></申請書>";

/// 末端の欄をすべて入力欄として並べる画面定義。
const INPUT_XSL: &str = r#"<xsl:stylesheet version="1.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
<xsl:output method="html"/>
<xsl:template match="/"><form><xsl:apply-templates select="//*[not(*)]"/></form></xsl:template>
<xsl:template match="*">
  <xsl:variable name="path"><xsl:for-each select="ancestor-or-self::*">/<xsl:value-of select="name()"/><xsl:if test="self::申請物件">[<xsl:value-of select="count(preceding-sibling::申請物件) + 1"/>]</xsl:if></xsl:for-each></xsl:variable>
  <input type="text" name="{$path}" value="{.}">
    <xsl:attribute name="id"><xsl:choose>
      <xsl:when test="self::登記所コード">atesakiToukizyoCode</xsl:when>
      <xsl:when test="self::宛先登記所名">atesakiToukizyoName</xsl:when>
      <xsl:when test="self::区分">uketoriBashoKubun</xsl:when>
      <xsl:when test="self::名称">serviceCenterName</xsl:when>
      <xsl:when test="self::コード">serviceCenterCode</xsl:when>
    </xsl:choose></xsl:attribute>
  </input>
</xsl:template>
<xsl:template match="操作制御">
  <select name="/登記申請書/制御情報/操作制御">
    <option value="オンライン"><xsl:if test=". = 'オンライン'"><xsl:attribute name="selected">selected</xsl:attribute></xsl:if></option>
    <option value="直接入力"><xsl:if test=". = '直接入力'"><xsl:attribute name="selected">selected</xsl:attribute></xsl:if></option>
  </select>
</xsl:template>
</xsl:stylesheet>"#;

const VARIED_XSL: &str = r#"<xsl:stylesheet version="1.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
<xsl:output method="html"/>
<xsl:template match="/申請書/本文"><form>
  <input type="text" name="/申請書/本文/必須" value="{必須}" valcheck="m,z"/>
  <input type="text" name="/申請書/本文/条件" value="{条件}" valcheck="subM" title="代理人が申請するときだけ、委任を受けた人の氏名を書く"/>
  <input type="text" name="/申請書/本文/見本" value="{見本}" title="短い説明"/>
  <input type="text" name="/申請書/本文/数量" value="{数量}" valcheck="h,r_1_50,mx_2"/>
  <select name="/申請書/本文/区分">
    <option value="甲"><xsl:if test="区分 = '甲'"><xsl:attribute name="selected">selected</xsl:attribute></xsl:if></option>
    <option value="乙"><xsl:if test="区分 = '乙'"><xsl:attribute name="selected">selected</xsl:attribute></xsl:if></option>
  </select>
  <input type="radio" name="/申請書/本文/要否" value="要"/>
  <input type="hidden" name="/申請書/本文/要否" value="{要否}"/>
  <input type="text" name="/申請書/本文/固定" value="決まり"/>
  <input type="text" name="/申請書/本文/自由" value="{自由}"/>
  <xsl:for-each select="明細"><input type="text" name="/申請書/本文/明細[{position()}]/内容" value="{内容}"/></xsl:for-each>
</form></xsl:template>
</xsl:stylesheet>"#;

struct Fixture {
    dir: PathBuf,
    library: FormLibrary,
    catalog: Catalog,
    offices: Offices,
}

impl Fixture {
    fn new() -> Self {
        Self::on(2026, 1, 1)
    }

    /// 登記所の一覧を、指定した日に有効なものにする。
    fn on(year: i32, month: u32, day: u32) -> Self {
        let today = NaiveDate::from_ymd_opt(year, month, day).unwrap();
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "touki-small-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        write_install(&dir);
        let install = Install::at(dir.clone());
        Self {
            catalog: Catalog::load(&install).unwrap(),
            offices: Offices::load(&install, today).unwrap(),
            library: FormLibrary::new(install).unwrap(),
            dir,
        }
    }

    /// AI に渡す機能。下書きは一時フォルダーの中に作る。
    fn bridge(&self) -> Bridge {
        Bridge::new(Install::at(self.dir.clone()), self.dir.join("下書き")).unwrap()
    }

    fn check(&self, request: &Request) -> Checked {
        draft::check(&self.library, &self.catalog, &self.offices, request).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn write_install(dir: &Path) {
    let put = |relative: &str, bytes: &[u8]| {
        let path = dir.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    put(
        "様式/申請書分類.xml",
        format!(
            "<分類 リリース日=\"20260101\"><区分 名称=\"見本\"><様式 ID=\"{CERTIFICATE}\">証明書請求</様式><様式 ID=\"{NO_OFFICE}\">登記所なし（同時申請・書面申請・事前提出）</様式><様式 ID=\"{VARIED}\">いろいろな欄</様式><様式 ID=\"{WITHDRAWAL}\">取下書</様式></区分></分類>"
        )
        .as_bytes(),
    );
    put("Resources/HaishiYoshikiJohoData.csv", b"0\r\n");
    for (id, xml, input) in [
        (CERTIFICATE, CERTIFICATE_XML, INPUT_XSL),
        (NO_OFFICE, NO_OFFICE_XML, INPUT_XSL),
        (VARIED, VARIED_XML, VARIED_XSL),
        (WITHDRAWAL, NO_OFFICE_XML, INPUT_XSL),
    ] {
        let zip = archive::write(&[
            (format!("{id}.xml"), xml.into()),
            ("index.rdf".to_owned(), "<索引/>".into()),
            (format!("{id}.xsl"), "<表示/>".into()),
            (format!("{id}Input.xsl"), input.into()),
        ])
        .unwrap();
        put(&format!("様式/見本/{id}.zip"), &zip);
    }
    let examples: String = ["1-1役員変更", "1-2本店移転", "2商号変更", "3目的変更"]
        .iter()
        .map(|name| {
            format!("<T1><REINAME>{name}</REINAME><REIVALUE>「{name}」の文</REIVALUE></T1>")
        })
        .collect();
    put(
        "Resources/SakuseiRei.xml",
        format!("<例><SHUBETSU><TABLEID>T1</TABLEID><SHUBETSUNAME>株式会社</SHUBETSUNAME></SHUBETSU>{examples}</例>").as_bytes(),
    );
    // どの一覧から選ばれたかが分かるよう、登記所の名前に一覧の種類を入れる。
    for (_, _, folder, label) in OfficeKind::ALL {
        put(
            &format!("Resources/Site_inf/{folder}/site_information.csv"),
            format!(
                "0,,,,,\r\n1,0100,東京都,{label}甲,20050101,99991231\r\n2,0101,東京都,{label}乙,20050101,99991231"
            )
            .as_bytes(),
        );
    }
    put(
        "Resources/Site_inf/information_sc/service_center_information.csv",
        "0,,,,,,,,\r\n1,010001,0101,東京都,見本センター,20140101,99991231,20140101,99991231"
            .as_bytes(),
    );
}

fn request(id: &str, office_code: &str, values: &[(String, &str)]) -> Request {
    Request {
        procedure_id: id.to_owned(),
        title: "見本".to_owned(),
        office_code: office_code.to_owned(),
        values: values
            .iter()
            .map(|(p, v)| (p.clone(), (*v).to_owned()))
            .collect(),
        ..Request::default()
    }
}

fn now() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 12, 29, 1, 2, 3).unwrap()
}

/// 下書きに入る申請書の本体。
fn application(checked: &Checked) -> Element {
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
    let id = &checked.form_id;
    let outer = Archive::read(&checked.package(now()).unwrap(), "outer").unwrap();
    let case = Archive::read(outer.get(&format!("001{id}.zip")).unwrap(), "case").unwrap();
    let xml = case.text(&format!("署名・送信/{id}.xml")).unwrap();
    Document::parse(&xml).unwrap().root
}

fn text(root: &Element, name: &str) -> String {
    root.find(name).unwrap().text()
}

/// 物件ごとの、管轄登記所のコード・名前・識別。
fn jurisdictions(root: &Element) -> Vec<[String; 3]> {
    root.child("申請書情報")
        .unwrap()
        .elements()
        .filter(|e| e.name == "申請物件")
        .map(|e| ["管轄登記所コード", "管轄登記所名", "管轄情報識別"].map(|n| text(e, n)))
        .collect()
}

#[test]
fn 複数の物件では図面と地図の順に提出先の一覧を決める() {
    let fixture = Fixture::new();
    for (kinds, office, code, each) in [
        (["登記事項", "登記事項"], "不動産甲", "01", ["01", "01"]),
        (["登記事項", "地図"], "地図甲", "02", ["01", "02"]),
        (["地図", "図面"], "図面甲", "03", ["02", "03"]),
        (["図面", "地図"], "図面甲", "03", ["03", "02"]),
    ] {
        let mut r = request(
            CERTIFICATE,
            "0100",
            &[
                (format!("{ITEM}/請求種類"), kinds[0]),
                (format!("{ITEM}[2]/請求種類"), kinds[1]),
            ],
        );
        r.add = vec![Addition {
            path: ITEM.to_owned(),
            like: String::new(),
        }];
        let checked = fixture.check(&r);
        let root = application(&checked);
        assert_eq!(checked.office_name, office, "{kinds:?}");
        assert_eq!(text(&root, "宛先登記所名"), office, "{kinds:?}");
        assert_eq!(text(&root, "提出先情報識別"), code, "{kinds:?}");
        let found: Vec<String> = jurisdictions(&root)
            .into_iter()
            .map(|[_, _, code]| code)
            .collect();
        assert_eq!(found, each, "{kinds:?}");
    }
}

#[test]
fn 管轄が空なら宛先で補い書いてあれば一覧の名前を入れる() {
    let fixture = Fixture::new();
    for (written, kind, expected) in [
        (None, "登記事項", ["0100", "不動産甲", "01"]),
        (Some("0101"), "登記事項", ["0101", "不動産乙", "01"]),
        (Some("0101"), "地図", ["0101", "不動産乙", "03"]),
    ] {
        let mut values = vec![(format!("{ITEM}/請求種類"), kind)];
        values.extend(written.map(|code| (format!("{ITEM}/管轄登記所/管轄登記所コード"), code)));
        let r = request(CERTIFICATE, "0100", &values);
        let root = application(&fixture.check(&r));
        assert_eq!(jurisdictions(&root), [expected], "{written:?} {kind}");
    }
}

#[test]
fn 管轄に空文字を書いたら書かないときと同じに補う() {
    let fixture = Fixture::new();
    for (office, column, expected) in [
        ("0100", "管轄登記所コード", ["0100", "不動産甲", "01"]),
        ("0100", "管轄登記所名", ["0100", "不動産甲", "01"]),
        ("", "管轄登記所コード", ["", "", "01"]),
    ] {
        let path = format!("{ITEM}/管轄登記所/{column}");
        let written = fixture.check(&request(CERTIFICATE, office, &[(path, "")]));
        assert_eq!(
            jurisdictions(&application(&written)),
            [expected],
            "{office} {column}"
        );
    }

    // 補った結果と違う名前を書いたときは、これまでどおり知らせる。
    let path = format!("{ITEM}/管轄登記所/管轄登記所名");
    let errors = fixture
        .check(&request(CERTIFICATE, "0100", &[(path, "別の登記所")]))
        .errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("編集画面に反映されません"), "{errors:?}");
}

#[test]
fn 一覧にない登記所とセンターは断る() {
    let fixture = Fixture::new();
    let jurisdiction = format!("{ITEM}/管轄登記所/管轄登記所コード");
    for (office, center, written, expected) in [
        (
            "9999",
            "",
            "",
            "登記所コード 9999 は「不動産」の一覧にありません",
        ),
        (
            "0100",
            "",
            "9999",
            "登記所コード 9999 は「不動産」の一覧にありません",
        ),
        (
            "",
            "999999",
            "",
            "コード 999999 は「不動産」の一覧にありません",
        ),
    ] {
        let mut r = request(CERTIFICATE, office, &[(jurisdiction.clone(), written)]);
        r.service_center_code = center.to_owned();
        let errors = fixture.check(&r).errors;
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains(expected), "{errors:?}");
    }
}

#[test]
fn 証明サービスセンターを選ぶと受け持ちの登記所になる() {
    let fixture = Fixture::new();
    let mut r = request(CERTIFICATE, "", &[]);
    r.service_center_code = "010001".to_owned();
    let root = application(&fixture.check(&r));
    for (name, expected) in [
        ("区分", "サービスセンター"),
        ("名称", "見本センター"),
        ("コード", "010001"),
        ("登記所コード", "0101"),
        ("宛先登記所名", "不動産乙"),
    ] {
        assert_eq!(text(&root, name), expected, "{name}");
    }

    r.office_code = "0100".to_owned();
    assert_eq!(
        fixture.check(&r).errors,
        ["見本センター の証明書は登記所コード 0101 が受け持ちます。office_code は空にしてください"]
    );
}

#[test]
fn 取り扱いが始まる日から証明サービスセンターを選べる() {
    for (day, usable) in [((2013, 12, 31), false), ((2014, 1, 1), true)] {
        let mut r = request(CERTIFICATE, "", &[]);
        r.service_center_code = "010001".to_owned();
        let errors = Fixture::on(day.0, day.1, day.2).check(&r).errors;
        assert_eq!(errors.is_empty(), usable, "{day:?} {errors:?}");
    }
}

#[test]
fn 登記所を選ぶ欄のない様式では登記所の指定を断る() {
    let fixture = Fixture::new();
    for (office, center) in [("0100", ""), ("", "010001")] {
        let mut r = request(NO_OFFICE, office, &[]);
        r.service_center_code = center.to_owned();
        assert_eq!(
            fixture.check(&r).errors,
            ["この様式には登記所を選ぶ欄がありません。office_code は指定しないでください"]
        );
    }
    assert!(
        fixture
            .check(&request(NO_OFFICE, "", &[]))
            .errors
            .is_empty()
    );
}

#[test]
fn 欄を書いたときだけ直接入力に切り替える() {
    let fixture = Fixture::new();
    let name = "/登記申請書/申請書情報/申請人情報/氏名".to_owned();
    for (values, expected) in [
        (vec![], "オンライン"),
        (vec![(name, "法務太郎")], "直接入力"),
    ] {
        let root = application(&fixture.check(&request(CERTIFICATE, "", &values)));
        assert_eq!(text(&root, "操作制御"), expected);
    }
}

#[test]
fn 書いた値が編集画面に出るかと規則に合うかを確かめる() {
    let fixture = Fixture::new();
    let decoded = ": 半角の「+」と、「%41」のように「%」に英数字が続く書き方は、申請用総合ソフトが画面を開くときに別の文字へ変わってしまいます。全角で書くか、別の書き方にしてください";
    for (name, value, expected) in [
        ("自由", "そのまま", vec![]),
        ("自由", "\n前後の改行 ", vec![]),
        ("自由", "", vec![]),
        ("自由", "%41", vec![decoded]),
        ("自由", "1+1", vec![decoded]),
        ("非表示", "", vec![]),
        (
            "非表示",
            "値",
            vec![" は編集画面に表示されない欄なので書けません"],
        ),
        (
            "固定",
            "別の値",
            vec![
                " に「別の値」を入れても編集画面に反映されません。固定の欄か、関連する選択欄（要否など）を先に変える必要がある欄です",
            ],
        ),
        ("区分", "乙", vec![]),
        (
            "区分",
            "丙",
            vec![
                " に「丙」を入れても編集画面に反映されません。固定の欄か、関連する選択欄（要否など）を先に変える必要がある欄です。選べる値: 甲 / 乙",
            ],
        ),
        ("要否", "要", vec![]),
        (
            "要否",
            "不明",
            vec![" に「不明」は選べません。選べる値: 要"],
        ),
        ("数量", "５０", vec![]),
        ("数量", "51", vec![": 1〜50 の範囲で入力してください"]),
        (
            "数量",
            "多数の",
            vec![
                ": 使えない文字種です（半角数字・2文字以内・1〜50）",
                ": 3文字あります（半角数字・2文字以内・1〜50）",
                ": 1〜50 の範囲で入力してください",
            ],
        ),
    ] {
        let path = format!("/申請書/本文/{name}");
        let expected: Vec<String> = expected.iter().map(|e| format!("{path}{e}")).collect();
        let checked = fixture.check(&request(VARIED, "", &[(path, value)]));
        assert_eq!(checked.errors, expected, "{name} {value:?}");
    }
}

#[test]
fn 環境によって表示できない文字は注意にとどめる() {
    let fixture = Fixture::new();
    let checked = fixture.check(&request(
        VARIED,
        "",
        &[("/申請書/本文/自由".to_owned(), "𠮷野")],
    ));
    assert!(checked.errors.is_empty(), "{:?}", checked.errors);
    assert_eq!(
        checked.notes[0],
        "/申請書/本文/自由 の「𠮷」は環境によって表示できない文字です。編集画面で正しく見えるか確認してください"
    );
}

#[test]
fn 未入力の欄と見本のままの欄を分けて挙げる() {
    let fixture = Fixture::new();
    let sample = ("見本", "見本の値");
    let fixed = ("固定", "決まり");
    for (values, missing, conditional, untouched, complete) in [
        (
            vec![],
            vec!["必須"],
            vec!["条件"],
            vec![sample, fixed],
            false,
        ),
        (
            vec![("必須", ""), ("条件", "あり"), ("見本", "本人の値")],
            vec!["必須"],
            vec![],
            vec![fixed],
            false,
        ),
        (
            vec![("必須", "あり")],
            vec![],
            vec!["条件"],
            vec![sample, fixed],
            true,
        ),
    ] {
        let place = |name: &str| format!("/申請書/本文/{name}");
        let values: Vec<_> = values.iter().map(|(n, v)| (place(n), *v)).collect();
        let checked = fixture.check(&request(VARIED, "", &values));
        let places = |names: &[&str]| names.iter().map(|n| place(n)).collect::<Vec<_>>();
        let untouched: Vec<_> = untouched
            .iter()
            .map(|(n, v)| (place(n), (*v).to_owned()))
            .collect();
        assert_eq!(checked.missing, places(&missing), "{values:?}");
        assert_eq!(checked.conditional, places(&conditional), "{values:?}");
        assert_eq!(checked.untouched, untouched, "{values:?}");
        assert_eq!(checked.is_complete(), complete, "{values:?}");
    }
}

/// 案件が 2 件入った書き出しファイル。
fn two_cases(fixture: &Fixture) -> PathBuf {
    let mut entries = Vec::new();
    let mut export = String::from("<export><データ種類>申請データ</データ種類>");
    for id in [CERTIFICATE, VARIED] {
        let package = fixture.check(&request(id, "", &[])).package(now()).unwrap();
        let outer = Archive::read(&package, "outer").unwrap();
        let name = format!("001{id}.zip");
        export.push_str(&format!(
            "<申請データ><ファイル名>{name}</ファイル名><申請番号></申請番号></申請データ>"
        ));
        entries.push((name.clone(), outer.get(&name).unwrap().to_vec()));
    }
    export.push_str("</export>");
    entries.push(("export.xml".to_owned(), export.into_bytes()));
    let path = fixture.dir.join("書き出し.zip");
    std::fs::write(&path, archive::write(&entries).unwrap()).unwrap();
    path
}

/// 期待する返答の全文は `answers.txt` にある。場所と日時は実行ごとに変わるので置き換えて比べる。
#[test]
fn 機能ごとの返答の文章を保つ() {
    let fixture = Fixture::new();
    let bridge = fixture.bridge();
    let export = two_cases(&fixture);
    let mut answers = String::new();
    for (name, args) in [
        ("list_categories", json!({})),
        ("search_procedures", json!({"query": ""})),
        ("search_procedures", json!({"query": "zzzz"})),
        ("get_form", json!({"procedure_id": CERTIFICATE})),
        ("get_form", json!({"procedure_id": NO_OFFICE})),
        ("get_form", json!({"procedure_id": WITHDRAWAL})),
        ("get_form", json!({"procedure_id": VARIED})),
        (
            "get_form",
            json!({"procedure_id": VARIED, "section": "明細"}),
        ),
        (
            "get_form",
            json!({"procedure_id": VARIED, "section": "ない"}),
        ),
        ("writing_examples", json!({"query": "役員"})),
        ("writing_examples", json!({"query": ""})),
        ("writing_examples", json!({"query": "zzzz"})),
        ("find_office", json!({"kind": "不動産", "query": "東京"})),
        (
            "find_office",
            json!({"kind": "証明サービスセンター", "query": ""}),
        ),
        ("find_office", json!({"kind": "不動産", "query": "zzzz"})),
        ("find_office", json!({"kind": "x"})),
        (
            "check_draft",
            json!({"procedure_id": VARIED, "title": "見本", "values": [{"path": "/申請書/本文/数量", "value": "51"}]}),
        ),
        (
            "create_draft",
            json!({"procedure_id": VARIED, "title": "見本", "values": [{"path": "/申請書/本文/数量", "value": "51"}]}),
        ),
        (
            "create_draft",
            json!({"procedure_id": VARIED, "title": "見本"}),
        ),
        (
            "create_draft",
            json!({"procedure_id": VARIED, "title": "見本", "allow_incomplete": true}),
        ),
        (
            "create_draft",
            json!({"procedure_id": CERTIFICATE, "title": "見本", "office_code": "0100", "payer_kana": "ホウムタロウ"}),
        ),
        ("read_export", json!({"path": export})),
        ("read_export", json!({"path": export, "number": 2})),
        ("how_to_import", json!({})),
        ("zzzz", json!({})),
    ] {
        let answer = bridge
            .call(name, &args)
            .unwrap_or_else(|e| format!("（エラー）{e}"));
        answers.push_str(&format!("### {name} {args}\n{}\n\n", answer.trim_end()));
    }
    let drafts: Vec<PathBuf> = std::fs::read_dir(fixture.dir.join("下書き"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(drafts.len(), 2);
    for path in drafts {
        let shown = path.display().to_string();
        assert!(answers.contains(&shown), "{shown}");
        answers = answers.replace(&shown, "（下書きの場所）");
    }
    let export = json!(export).to_string();
    let answers = answers.replace(&export, "\"（書き出しの場所）\"");
    let expected = include_str!("answers.txt");
    for (actual, expected) in answers.split("### ").zip(expected.split("### ")) {
        assert_eq!(actual, expected);
    }
    assert_eq!(answers, expected);
}
