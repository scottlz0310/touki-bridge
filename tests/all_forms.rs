//! 本物の様式ファイルを使う点検。申請用総合ソフトが無い PC では何もしない。

use chrono::Local;
use touki_bridge::archive::Archive;
use touki_bridge::catalog::Catalog;
use touki_bridge::draft::{self, Request, is_office_field};
use touki_bridge::export_reader;
use touki_bridge::form::access::is_protected;
use touki_bridge::form::{Field, FormLibrary, Kind, parse_path};
use touki_bridge::install::Install;
use touki_bridge::offices::Offices;
use touki_bridge::rules::Charset;

const THREADS: usize = 6;

/// 元の画面定義が、値を固定しているか、ほかの選択欄に連動させている欄。
/// 単独で書くと断られるのが正しい。
const LINKED: [&str; 8] = [
    "/閉鎖年月日",
    "/申出登録完了通知の交付方法",
    "/支店営業所情報/支店営業所",
    "/申請人情報/資格",
    "/申請対象/その他の事項",
    "/問合手続き情報/登記名義人/",
    "/対象受付番号/番号指定方法",
    "/申請書情報/登記原因証明情報",
];

fn sample(field: &Field) -> String {
    let rules = &field.rules;
    if let Kind::Choice(choices) = &field.kind {
        return choices.last().cloned().unwrap_or_default();
    }
    let len = rules.fixed_len.unwrap_or(1);
    match rules.charset {
        Some(Charset::HalfDigits) if rules.range.is_some() => rules.range.unwrap().0.to_string(),
        Some(Charset::HalfDigits | Charset::Half) => "1".repeat(len),
        Some(Charset::FullDigits) => "１".repeat(len),
        _ => "試".repeat(len),
    }
}

/// すべての様式で、書ける欄 1 つずつに値を入れ、編集画面に反映されるかを数える。
#[test]
fn すべての様式を読み込んで下書きにできる() {
    let Ok(install) = Install::find() else { return };
    let catalog = Catalog::load(&install).unwrap();
    let offices = Offices::load(&install, Local::now().date_naive()).unwrap();
    let ids: Vec<&str> = catalog
        .procedures
        .iter()
        .filter(|p| !p.is_withdrawal())
        .map(|p| p.id.as_str())
        .collect();
    let failures: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..THREADS)
            .map(|n| {
                let (install, catalog, offices, ids) = (&install, &catalog, &offices, &ids);
                scope.spawn(move || {
                    let library = FormLibrary::new(install.clone()).unwrap();
                    let mut failures = Vec::new();
                    for id in ids.iter().skip(n).step_by(THREADS) {
                        if let Err(e) = exercise(&library, catalog, offices, id) {
                            failures.push(format!("{id}: {e}"));
                        }
                    }
                    failures
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect()
    });
    println!("{} 様式中 {} 様式で問題", ids.len(), failures.len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn exercise(
    library: &FormLibrary,
    catalog: &Catalog,
    offices: &Offices,
    id: &str,
) -> Result<(), String> {
    let form = library.load(id).map_err(|e| e.to_string())?;
    // 選択欄は互いに影響して表示が変わるので、文字を入れる欄だけをまとめて試す。
    let values: Vec<_> = form
        .fields
        .iter()
        .filter(|f| matches!(f.kind, Kind::Text | Kind::Multiline))
        .filter(|f| !is_office_field(f) && !f.path.contains("/管轄登記所"))
        .filter(|f| !is_protected(&parse_path(&f.path).unwrap()))
        .filter(|f| {
            !LINKED
                .iter()
                .any(|l| format!("{}/", f.path).contains(&format!("{}/", l.trim_end_matches('/'))))
        })
        .map(|f| (f.path.clone(), sample(f)))
        .collect();
    let office_code = draft::office_kind(&form)
        .map(|kind| offices.list(kind)[0].code.clone())
        .unwrap_or_default();
    let request = Request {
        procedure_id: id.to_owned(),
        title: "試験".to_owned(),
        payer_kana: "シケン".to_owned(),
        office_code,
        values: values.clone(),
        ..Request::default()
    };
    let checked = draft::check(library, catalog, offices, &request).map_err(|e| e.to_string())?;
    if !checked.errors.is_empty() {
        return Err(format!(
            "{}/{} {}",
            checked.errors.len(),
            values.len(),
            checked
                .errors
                .iter()
                .take(8)
                .cloned()
                .collect::<Vec<_>>()
                .join(" | ")
        ));
    }
    let bytes = checked
        .package(chrono::Local::now())
        .map_err(|e| e.to_string())?;
    let cases = export_reader::parse(&bytes).map_err(|e| e.to_string())?;
    let read = &cases[0];
    if read.procedure_id != id || read.status != "作成中" || !read.application_number.is_empty()
    {
        return Err("作った下書きの一覧情報が想定と違います".to_owned());
    }
    for (path, value) in &values {
        if !value.is_empty() && !read.values.iter().any(|(p, v)| p == path && v == value) {
            return Err(format!("{path} の値が下書きに残っていません"));
        }
    }
    Ok(())
}

struct Fixture {
    library: FormLibrary,
    catalog: Catalog,
    offices: Offices,
}

impl Fixture {
    fn new() -> Option<Self> {
        let install = Install::find().ok()?;
        Some(Self {
            catalog: Catalog::load(&install).unwrap(),
            offices: Offices::load(&install, Local::now().date_naive()).unwrap(),
            library: FormLibrary::new(install).unwrap(),
        })
    }

    fn check(&self, request: &Request) -> draft::Checked {
        draft::check(&self.library, &self.catalog, &self.offices, request).unwrap()
    }

    fn read_back(&self, request: &Request) -> export_reader::Case {
        let checked = self.check(request);
        assert!(checked.errors.is_empty(), "{:?}", checked.errors);
        let bytes = checked.package(chrono::Local::now()).unwrap();
        export_reader::parse(&bytes).unwrap().remove(0)
    }
}

fn request(id: &str, values: &[(&str, &str)]) -> Request {
    Request {
        procedure_id: id.to_owned(),
        title: "見本".to_owned(),
        payer_kana: "ホウム　タロウ".to_owned(),
        values: values
            .iter()
            .map(|(p, v)| ((*p).to_owned(), (*v).to_owned()))
            .collect(),
        ..Request::default()
    }
}

fn value<'a>(case: &'a export_reader::Case, path: &str) -> &'a str {
    case.values
        .iter()
        .find(|(p, _)| p == path)
        .map_or("", |(_, v)| v.as_str())
}

const ITEM: &str = "/登記申請書/申請書情報/申請物件";

#[test]
fn 証明書請求で物件を増やし登記所が連動する() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let second = format!("{ITEM}[2]");
    let mut r = request(
        "HM0500000100001",
        &[
            ("/登記申請書/申請書情報/申請人情報/氏名", "法務 太郎"),
            (
                &format!("{ITEM}/物件特定情報/地番区域情報"),
                "見本市見本町1丁目",
            ),
            (&format!("{ITEM}/物件特定情報/地番家屋番号情報"), "1-2"),
            (&format!("{second}/物件特定情報/物件種別"), "建物"),
            (&format!("{second}/請求種類"), "図面"),
        ],
    );
    r.office_code = "0100".to_owned();
    r.add = vec![draft::Addition {
        path: ITEM.to_owned(),
        like: String::new(),
    }];
    let case = fixture.read_back(&r);
    let expected = [
        (
            "/登記申請書/申請書情報/申請人情報/氏名".to_owned(),
            "法務　太郎",
        ),
        (format!("{ITEM}/物件特定情報/地番家屋番号情報"), "１－２"),
        (format!("{ITEM}/管轄登記所/管轄登記所名"), "東京法務局"),
        (format!("{second}/物件特定情報/物件種別"), "建物"),
        (
            "/登記申請書/申請書情報/宛先登記所/登記所コード".to_owned(),
            "0100",
        ),
    ];
    for (path, want) in expected {
        assert_eq!(value(&case, &path), want, "{path}");
    }
    assert_eq!(case.office, "東京法務局");

    // 図面の請求が混ざると、提出先の一覧も図面用に切り替わる。
    let xml = application_xml(&fixture.check(&r));
    for (tag, wants) in [
        ("管轄情報識別", vec!["01", "03"]),
        ("提出先情報識別", vec!["03"]),
    ] {
        let found: Vec<&str> = xml
            .split(&format!("<{tag}>"))
            .skip(1)
            .map(|rest| rest.split('<').next().unwrap())
            .collect();
        assert_eq!(found, wants, "{tag}");
    }
}

fn application_xml(checked: &draft::Checked) -> String {
    let bytes = checked.package(chrono::Local::now()).unwrap();
    let id = &checked.form_id;
    let outer = Archive::read(&bytes, "outer").unwrap();
    let inner = Archive::read(outer.get(&format!("001{id}.zip")).unwrap(), "inner").unwrap();
    inner.text(&format!("署名・送信/{id}.xml")).unwrap()
}

/// 本物の取り込み部品で確かめるための見本を書き出す。普段の試験では動かさない。
#[test]
#[ignore = "TOUKI_SAMPLE_DIR で指定した場所へ見本を書き出す"]
fn 取り込み確認用の見本を書き出す() {
    let dir = std::path::PathBuf::from(std::env::var("TOUKI_SAMPLE_DIR").unwrap());
    let fixture = Fixture::new().unwrap();
    for procedure in fixture
        .catalog
        .procedures
        .iter()
        .filter(|p| !p.is_withdrawal())
    {
        let checked = fixture.check(&request(&procedure.id, &[]));
        assert!(checked.errors.is_empty(), "{:?}", checked.errors);
        let bytes = checked.package(chrono::Local::now()).unwrap();
        std::fs::write(dir.join(format!("{}.zip", procedure.id)), bytes).unwrap();
    }
}

#[test]
fn 物件欄が空の様式にも種類を選んで物件を足せる() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let item = "/登記申請書/申請書情報/申請物件情報/申請物件";
    for like in ["土地", "一般建物", "区分建物（専有）"] {
        let mut r = request("HM0501200110001", &[]);
        r.add = vec![draft::Addition {
            path: item.to_owned(),
            like: like.to_owned(),
        }];
        let path = format!("{item}/物件特定情報/地番区域情報");
        r.values = vec![(path.clone(), "見本市".to_owned())];
        let case = fixture.read_back(&r);
        assert_eq!(value(&case, &format!("{item}/物件特定情報/物件種別")), like);
        assert_eq!(value(&case, &path), "見本市");
    }
}

#[test]
fn 誤った指定はまとめて断る() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let mut r = request(
        "HM0500000100001",
        &[
            ("/登記申請書/申請情報/手続ID", "x"),
            ("/登記申請書/申請書情報/存在しない欄", "x"),
            (&format!("{ITEM}/通数"), "100"),
            (&format!("{ITEM}/請求種類"), "写真"),
        ],
    );
    r.office_code = "9999".to_owned();
    r.remove = vec![ITEM.to_owned()];
    let checked = fixture.check(&r);
    assert_eq!(checked.errors.len(), 6, "{:#?}", checked.errors);
    assert!(checked.package(chrono::Local::now()).is_err());
}

#[test]
fn 地積の小数点は元のソフトの保存形式にそろえる() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let item = "/登記申請書/申請書情報/申請物件情報/申請物件";
    let form = fixture.library.load("HM0501200110001").unwrap();
    let path = form
        .places
        .iter()
        .find(|p| p.starts_with(item) && p.ends_with("/土地の表示/土地の表示履歴欄/地積"))
        .unwrap();
    let mut r = request("HM0501200110001", &[(path, "１２３．４５")]);
    r.add = vec![draft::Addition {
        path: item.to_owned(),
        like: "土地".to_owned(),
    }];
    assert_eq!(value(&fixture.read_back(&r), path), "１２３・４５");
}

/// 半角の欄では全角へ逃がせないので、化ける文字を断れることが要になる。
#[test]
fn 画面を開くと化ける文字は断る() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let (id, path) = fixture
        .catalog
        .procedures
        .iter()
        .filter(|p| !p.is_withdrawal())
        .find_map(|p| {
            let form = fixture.library.load(&p.id).unwrap();
            let field = form.fields.iter().find(|f| {
                f.kind == Kind::Text
                    && f.rules.charset == Some(Charset::Half)
                    && !is_office_field(f)
                    && !is_protected(&parse_path(&f.path).unwrap())
            })?;
            Some((p.id.as_str(), field.path.clone()))
        })
        .unwrap();
    for (input, garbled) in [("a+b", true), ("%41", true), ("a-b", false)] {
        let checked = fixture.check(&request(id, &[(&path, input)]));
        let found = checked
            .errors
            .iter()
            .any(|e| e.contains("別の文字へ変わって"));
        assert_eq!(found, garbled, "{id} {path} {input}: {:?}", checked.errors);
    }
}

#[test]
fn 取下書は断る() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    let r = request("HM0505000100001", &[]);
    let error = draft::check(&fixture.library, &fixture.catalog, &fixture.offices, &r);
    assert!(error.err().unwrap().to_string().contains("取下"));
}

#[test]
fn 同じ物件の削除指定は一度だけ適用する() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    for (first, duplicate, remaining) in [("", "[1]", "2"), ("[2]", "[2]", "1")] {
        let mut r = request(
            "HM0500000100001",
            &[
                (&format!("{ITEM}/通数"), "1"),
                (&format!("{ITEM}[2]/通数"), "2"),
                (&format!("{ITEM}[3]/通数"), "3"),
            ],
        );
        r.add = (0..2)
            .map(|_| draft::Addition {
                path: ITEM.into(),
                like: String::new(),
            })
            .collect();
        r.remove = vec![format!("{ITEM}{first}"), format!("{ITEM}{duplicate}")];
        let case = fixture.read_back(&r);
        assert_eq!(value(&case, &format!("{ITEM}/通数")), remaining);
        assert_eq!(value(&case, &format!("{ITEM}[2]/通数")), "3");
        assert_eq!(value(&case, &format!("{ITEM}[3]/通数")), "");
    }
}

#[test]
fn 単一の欄とその親は増やせない() {
    let Some(fixture) = Fixture::new() else {
        return;
    };
    for path in [
        "/登記申請書/申請書情報/申請人情報/氏名",
        "/登記申請書/申請書情報/申請人情報",
        "/登記申請書/申請書情報",
    ] {
        let mut r = request("HM0500000100001", &[]);
        r.add.push(draft::Addition {
            path: path.into(),
            like: String::new(),
        });
        let checked = fixture.check(&r);
        assert!(
            checked.errors.iter().any(|e| e.contains("増やせません")),
            "{path}: {:?}",
            checked.errors
        );
    }
}
