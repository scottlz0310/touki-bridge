//! 様式 1 つ分の定義（ひな形 XML と入力欄）を読む。

pub mod access;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use scraper::{ElementRef, Html, Selector};

use crate::archive::Archive;
use crate::error::{Error, IoContext, Result};
use crate::install::Install;
use crate::msxml::Stylesheet;
use crate::rules::{Rules, url_decode};
use crate::xml::{Document, Element};

/// 1 区切り分の場所。`申請物件[2]` なら name=申請物件, index=2。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Step {
    pub name: String,
    pub index: usize,
}

pub fn parse_path(path: &str) -> Result<Vec<Step>> {
    let bad = || Error::msg(format!("場所の書き方が正しくありません: {path}"));
    let mut steps = Vec::new();
    for part in path.split('/').filter(|p| !p.is_empty()) {
        let step = match part.split_once('[') {
            Some((name, rest)) => {
                let index = rest.strip_suffix(']').and_then(|n| n.parse().ok());
                Step {
                    name: name.to_owned(),
                    index: index.filter(|n| *n >= 1).ok_or_else(bad)?,
                }
            }
            None => Step {
                name: part.to_owned(),
                index: 1,
            },
        };
        steps.push(step);
    }
    if steps.len() < 2 {
        return Err(bad());
    }
    Ok(steps)
}

/// 比較用の正規形。1 番目の添え字は省く。
pub fn format_path(steps: &[Step]) -> String {
    steps
        .iter()
        .map(|s| {
            if s.index == 1 {
                format!("/{}", s.name)
            } else {
                format!("/{}[{}]", s.name, s.index)
            }
        })
        .collect()
}

pub fn canonical(path: &str) -> Result<String> {
    Ok(format_path(&parse_path(path)?))
}

/// 添え字を全部落とした形。繰り返し欄の「型」を表す。
pub fn generic(steps: &[Step]) -> String {
    steps.iter().map(|s| format!("/{}", s.name)).collect()
}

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

/// 同じ仲間（ID の先頭 7 文字が同じ）の様式から集めた手本。
/// 物件欄が空の様式に物件を足すときなどに使う。
#[derive(Default)]
pub struct Family {
    pub paths: HashSet<String>,
    /// 物件の手本。場所の型と物件種別（土地・一般建物など）ごとに 1 つ。
    pub samples: Vec<Sample>,
}

pub struct Sample {
    pub path: String,
    pub label: String,
    pub element: Element,
}

/// 物件の種類を表す見出し。物件でなければ `None`。
pub fn property_label(element: &Element) -> Option<String> {
    let info = element.child("物件特定情報")?;
    let label = info.child("物件種別").map(Element::text)?;
    (!label.is_empty()).then_some(label)
}

pub struct Form {
    pub id: String,
    pub template: Document,
    pub index: Document,
    pub display_xsl: Vec<u8>,
    pub fields: Vec<Field>,
    pub family: Rc<Family>,
    /// この様式で使える場所の型。ひな形に無くても画面か仲間の様式に出てくるものを含む。
    pub places: HashSet<String>,
    sheet: Rc<Stylesheet>,
}

impl Form {
    pub fn render(&self, document: &Document) -> Result<Vec<Field>> {
        extract_fields(&self.sheet.render(&document.to_xml())?)
    }

    pub fn field(&self, path: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.path == path)
    }
}

pub struct FormLibrary {
    install: Install,
    work_dir: PathBuf,
    sheets: RefCell<HashMap<String, Rc<Stylesheet>>>,
    families: RefCell<HashMap<String, Rc<Family>>>,
}

impl FormLibrary {
    pub fn new(install: Install) -> Result<Self> {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let work_dir =
            std::env::temp_dir().join(format!("touki-bridge-{}-{serial}", std::process::id()));
        std::fs::create_dir_all(&work_dir).context("作業用フォルダーを作れません")?;
        Ok(Self {
            install,
            work_dir,
            sheets: RefCell::default(),
            families: RefCell::default(),
        })
    }

    pub fn install(&self) -> &Install {
        &self.install
    }

    pub fn load(&self, id: &str) -> Result<Form> {
        let (folder, zip_path) = self.locate(id)?;
        let own = read_zip(&zip_path)?;
        // 不動産の登記申請書は、画面定義を種類ごとの代表様式だけが持っている。
        let owner = representative(id).unwrap_or(id);
        let shared = if owner == id {
            None
        } else {
            Some(read_zip(&zip_path.with_file_name(format!("{owner}.zip")))?)
        };
        let source = shared.as_ref().unwrap_or(&own);
        let sheet = self.sheet(owner, &folder, source)?;
        let template = Document::parse(&own.text(&format!("{id}.xml"))?)?;
        let index = Document::parse(&own.text("index.rdf")?)?;
        let display_xsl = source
            .get(&format!("{owner}.xsl"))
            .ok_or_else(|| Error::msg(format!("様式 {id} の表示用ファイルがありません")))?
            .to_vec();
        let family = self.family(id, &zip_path)?;
        let mut form = Form {
            id: id.to_owned(),
            template,
            index,
            display_xsl,
            fields: Vec::new(),
            places: family.paths.clone(),
            family,
            sheet,
        };
        form.fields = form.render(&form.template)?;
        for field in &form.fields {
            let steps = parse_path(&field.path)?;
            for depth in 1..=steps.len() {
                form.places.insert(generic(&steps[..depth]));
            }
        }
        Ok(form)
    }

    fn locate(&self, id: &str) -> Result<(String, PathBuf)> {
        let valid =
            id.starts_with("HM") && id.len() == 15 && id.chars().all(|c| c.is_ascii_alphanumeric());
        if valid {
            let root = self.install.path("様式");
            for entry in std::fs::read_dir(&root).context("様式フォルダーを開けません")?
            {
                let dir = entry.context("様式フォルダーを読めません")?;
                let path = dir.path().join(format!("{id}.zip"));
                if path.is_file() {
                    return Ok((dir.file_name().to_string_lossy().into_owned(), path));
                }
            }
        }
        Err(Error::msg(format!(
            "様式 {id} はありません。search_procedures で様式の ID を調べてください"
        )))
    }

    fn sheet(&self, owner: &str, folder: &str, source: &Archive) -> Result<Rc<Stylesheet>> {
        if let Some(sheet) = self.sheets.borrow().get(owner) {
            return Ok(sheet.clone());
        }
        let dir = self.work_dir.join(owner);
        std::fs::create_dir_all(&dir).context("作業用フォルダーを作れません")?;
        let common = self
            .install
            .path("様式")
            .join("共通")
            .join(folder)
            .join("CommonInput.xsl");
        if common.is_file() {
            std::fs::copy(&common, dir.join("CommonInput.xsl"))
                .context("共通の画面定義を読めません")?;
        }
        let input = source
            .get(&format!("{owner}Input.xsl"))
            .ok_or_else(|| Error::msg(format!("様式 {owner} の画面定義がありません")))?;
        let path = dir.join("Input.xsl");
        std::fs::write(&path, input).context("画面定義を書き出せません")?;
        let sheet = Rc::new(Stylesheet::load(&path)?);
        self.sheets
            .borrow_mut()
            .insert(owner.to_owned(), sheet.clone());
        Ok(sheet)
    }

    fn family(&self, id: &str, zip_path: &Path) -> Result<Rc<Family>> {
        let group = id[..7].to_owned();
        if let Some(family) = self.families.borrow().get(&group) {
            return Ok(family.clone());
        }
        let mut family = Family::default();
        let dir = zip_path
            .parent()
            .ok_or_else(|| Error::msg("様式フォルダーが分かりません"))?;
        let mut paths = Vec::new();
        for entry in std::fs::read_dir(dir).context("様式フォルダーを開けません")? {
            paths.push(entry.context("様式フォルダーを読めません")?.path());
        }
        paths.sort();
        for path in paths {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            if stem.starts_with(&group) && path.extension().is_some_and(|e| e == "zip") {
                let doc = Document::parse(&read_zip(&path)?.text(&format!("{stem}.xml"))?)?;
                family.collect(&doc.root, String::new());
            }
        }
        let family = Rc::new(family);
        self.families.borrow_mut().insert(group, family.clone());
        Ok(family)
    }
}

impl Family {
    fn collect(&mut self, element: &Element, prefix: String) {
        let path = format!("{prefix}/{}", element.name);
        if let Some(label) = property_label(element)
            && !self
                .samples
                .iter()
                .any(|s| s.path == path && s.label == label)
        {
            self.samples.push(Sample {
                path: path.clone(),
                label,
                element: element.clone(),
            });
        }
        for child in element.elements() {
            self.collect(child, path.clone());
        }
        self.paths.insert(path);
    }
}

impl Drop for FormLibrary {
    fn drop(&mut self) {
        // 中身は様式定義の写しだけ。消せなくても一時フォルダーに残るだけなので失敗は無視する。
        let _ = std::fs::remove_dir_all(&self.work_dir);
    }
}

fn read_zip(path: &Path) -> Result<Archive> {
    let name = path.display().to_string();
    let bytes = std::fs::read(path).context(format!("{name} を読めません"))?;
    Archive::read(&bytes, &name)
}

/// 元のソフトの `TetsuzukiIdZipUtility.GetDaihyoYoshikiID` と同じ対応。
fn representative(id: &str) -> Option<&'static str> {
    Some(match id.get(..7)? {
        "HM05011" => "HM0501100110001",
        "HM05012" => "HM0501200110001",
        "HM05021" => "HM0502100110001",
        "HM05022" => "HM0502200100001",
        "HM05081" => "HM0508100110001",
        "HM05082" => "HM0508200110001",
        "HM05091" => "HM0509100110001",
        "HM05092" => "HM0509200100001",
        _ => return None,
    })
}

fn extract_fields(html: &str) -> Result<Vec<Field>> {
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
    fn 場所の表記をそろえる() {
        let cases = [
            ("/甲/乙[1]/丙", Some("/甲/乙/丙")),
            ("//甲/乙[2]", Some("/甲/乙[2]")),
            ("/甲/乙[0]", None),
            ("/甲/乙[x]", None),
            ("/甲", None),
        ];
        for (input, expected) in cases {
            assert_eq!(canonical(input).ok().as_deref(), expected, "{input}");
        }
    }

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
}
