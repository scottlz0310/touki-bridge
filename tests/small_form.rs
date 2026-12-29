//! 最小の様式と登記所データを使う点検。申請用総合ソフトが無い PC でも動く。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::{DateTime, Local, TimeZone};
use touki_bridge::archive::{self, Archive};
use touki_bridge::catalog::{Catalog, OfficeKind, Offices};
use touki_bridge::draft::{self, Addition, Checked, Request};
use touki_bridge::form::FormLibrary;
use touki_bridge::install::Install;
use touki_bridge::xml::{Document, Element};

/// 物件ごとに請求の種類と管轄を選べる証明書請求。元のソフトと同じ ID で特別扱いされる。
const CERTIFICATE: &str = "HM0500000100001";
/// 登記所を選ぶ欄のない様式。
const NO_OFFICE: &str = "HM0600000100001";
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

struct Fixture {
    dir: PathBuf,
    library: FormLibrary,
    catalog: Catalog,
    offices: Offices,
}

impl Fixture {
    fn new() -> Self {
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
            offices: Offices::load(&install).unwrap(),
            library: FormLibrary::new(install).unwrap(),
            dir,
        }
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
            "<分類 リリース日=\"20260101\"><区分 名称=\"見本\"><様式 ID=\"{CERTIFICATE}\">証明書請求</様式><様式 ID=\"{NO_OFFICE}\">登記所なし</様式></区分></分類>"
        )
        .as_bytes(),
    );
    put("Resources/HaishiYoshikiJohoData.csv", b"0\r\n");
    for (id, xml) in [(CERTIFICATE, CERTIFICATE_XML), (NO_OFFICE, NO_OFFICE_XML)] {
        let zip = archive::write(&[
            (format!("{id}.xml"), xml.into()),
            ("index.rdf".to_owned(), "<索引/>".into()),
            (format!("{id}.xsl"), "<表示/>".into()),
            (format!("{id}Input.xsl"), INPUT_XSL.into()),
        ])
        .unwrap();
        put(&format!("様式/見本/{id}.zip"), &zip);
    }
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
