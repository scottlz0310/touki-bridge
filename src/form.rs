//! 様式 1 つ分の定義（ひな形 XML と入力欄）を読む。

pub mod access;
mod fields;
mod path;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use fields::extract_fields;
pub use fields::{Field, Kind};
pub use path::{Step, canonical, format_path, generic, parse_path};

use crate::archive::Archive;
use crate::error::{Error, IoContext, Result};
use crate::install::Install;
use crate::msxml::Stylesheet;
use crate::xml::{Document, Element};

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
