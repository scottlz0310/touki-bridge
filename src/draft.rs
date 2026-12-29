//! 下書きの組み立てと点検、申請用総合ソフトの取り込みファイルの作成。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};

use crate::archive;
use crate::catalog::{Catalog, OfficeKind, Offices};
use crate::error::{Error, IoContext, Result};
use crate::form::{
    Field, Form, FormLibrary, Kind, Step, format_path, generic, parse_path, property_label,
};
use crate::rules::{strip_controls, to_full_width, unmappable_chars, url_decode};
use crate::xml::{Document, Element};

/// 元のソフトの件名の上限（`SC_02_F202.InitializeComponent` 0x4b8a98 の `textBoxKemmei`）。
pub const TITLE_MAX: usize = 30;
/// 元のソフトの納付用の氏名フリガナの上限（同 `textBoxShimeiHojinDantaimei`）。
pub const PAYER_MAX: usize = 24;
/// 使える文字は `SC_02_F202ViewData.ShimeiHojinDantaimeiCustomValidator` 0x4e1a68 と同じ。
const PAYER_CHARS: &str = "アイウエオカガキギクグケゲコゴサザシジスズセゼソゾタダチヂツヅテデトドナニヌネノハバパヒビピフブプヘベペホボポマミムメモヤユヨラリルレロワヲンヴ「」￥，．（）－ー／\u{3000}";
/// 元のソフトが保存時に「．」を「・」へ直す欄（`SC_02_F202.ReplaceChuten` 0x4b2498）。
const AREA_FIELDS: [&str; 4] = ["地積", "床面積", "他管轄地積", "他管轄床面積"];
/// 事前通知に基づく申出書だけは、一覧での申請書区分が異なる。
const PRIOR_NOTICE_ID: &str = "HM0506000100001";
const LAND_CERTIFICATE_ID: &str = "HM0500000100001";

#[derive(Debug, Clone, Default)]
pub struct Request {
    pub procedure_id: String,
    pub title: String,
    pub payer_kana: String,
    pub office_code: String,
    pub service_center_code: String,
    pub add: Vec<Addition>,
    pub values: Vec<(String, String)>,
    pub remove: Vec<String>,
}

/// 繰り返し欄を 1 つ増やす指定。`like` は物件の種類（土地・一般建物など）。
#[derive(Debug, Clone, Default)]
pub struct Addition {
    pub path: String,
    pub like: String,
}

pub struct Checked {
    pub form_id: String,
    pub procedure_name: String,
    pub title: String,
    pub office_name: String,
    office_code: String,
    document: Document,
    index: Document,
    display_xsl: Vec<u8>,
    /// 直すまで下書きを作れない問題。
    pub errors: Vec<String>,
    /// 必須なのに空の欄。
    pub missing: Vec<String>,
    /// 条件によって必須になる空の欄。
    pub conditional: Vec<String>,
    /// ひな形の値のまま変えていない欄。
    pub untouched: Vec<(String, String)>,
    pub notes: Vec<String>,
}

/// 利用者や LLM が直接書き換えてはいけない場所。
pub fn is_protected(steps: &[Step]) -> bool {
    let second = steps.get(1).map_or("", |s| s.name.as_str());
    let last = steps.last().map_or("", |s| s.name.as_str());
    matches!(
        second,
        "申請書区分" | "申請情報" | "補正申請" | "表題情報" | "制御情報"
    ) || second.starts_with("補正元")
        || matches!(
            last,
            "提出先情報識別" | "提出先コード" | "提出先名称" | "管轄情報識別"
        )
}

/// 登記所の選択に連動して元のソフトが埋める欄（id で見分ける）。
const OFFICE_IDS: [&str; 9] = [
    "atesakiToukizyoName",
    "atesakiToukizyoCode",
    "seigyoTeisyutuSakiName",
    "seigyoTeisyutuSakiCode",
    "depositPlaceName",
    "depositPlaceCode",
    "uketoriBashoKubun",
    "serviceCenterName",
    "serviceCenterCode",
];

pub fn is_office_field(field: &Field) -> bool {
    field.ids.iter().any(|id| OFFICE_IDS.contains(&id.as_str()))
}

fn paths_with_id(form: &Form, id: &str) -> Vec<String> {
    form.fields
        .iter()
        .filter(|f| f.ids.iter().any(|i| i == id))
        .map(|f| f.path.clone())
        .collect()
}

pub fn office_kind(form: &Form) -> Option<OfficeKind> {
    let code = form.template.root.find("提出先情報識別")?.text();
    let has_office = !paths_with_id(form, "atesakiToukizyoCode").is_empty()
        || !paths_with_id(form, "depositPlaceCode").is_empty();
    has_office.then(|| OfficeKind::from_code(&code)).flatten()
}

pub fn check(
    library: &FormLibrary,
    catalog: &Catalog,
    offices: &Offices,
    request: &Request,
) -> Result<Checked> {
    let procedure = catalog.get(&request.procedure_id)?;
    if procedure.is_withdrawal() {
        return Err(Error::msg(
            "取下書は、送信済みの申請をもとに作る必要があります。申請用総合ソフトの一覧で元の申請を選び、「取下」ボタンから作成してください",
        ));
    }
    let form = library.load(&request.procedure_id)?;
    let mut editor = Editor {
        form: &form,
        document: form.template.clone(),
        errors: Vec::new(),
        notes: Vec::new(),
        written: BTreeMap::new(),
    };
    for addition in &request.add {
        editor.attempt(|e| e.add(addition));
    }
    for (path, value) in &request.values {
        editor.attempt(|e| e.write(path, value));
    }
    editor.remove(&request.remove);
    let (office_code, office_name) = editor.set_office(offices, request)?;
    editor.follow_original(offices)?;

    let shown = form.render(&editor.document)?;
    editor.verify(&shown);

    let title = check_title(&request.title, &mut editor.errors);
    let payer = check_payer(&request.payer_kana, &mut editor.errors);
    let mut index = form.index.clone();
    if let Some(slot) = index.root.find_mut("氏名フリガナ") {
        slot.set_text(&payer);
    }

    let mut checked = Checked {
        form_id: form.id.clone(),
        procedure_name: procedure.name.clone(),
        title,
        office_name,
        office_code,
        document: editor.document,
        index,
        display_xsl: form.display_xsl.clone(),
        errors: editor.errors,
        missing: Vec::new(),
        conditional: Vec::new(),
        untouched: Vec::new(),
        notes: editor.notes,
    };
    if payer.is_empty() {
        checked
            .notes
            .push("納付用の氏名または法人団体名（全角カナ）が空です。手数料や登録免許税を電子納付するときに使われます".to_owned());
    }
    checked.review(&form, &shown, &editor.written);
    Ok(checked)
}

pub(crate) fn repeat_paths(form: &Form) -> Result<Vec<String>> {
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
    Ok(lines)
}

struct Editor<'a> {
    form: &'a Form,
    document: Document,
    errors: Vec<String>,
    notes: Vec<String>,
    /// 書き込んだ場所と、整えた後の値。
    written: BTreeMap<String, String>,
}

impl Editor<'_> {
    /// 1 か所の誤りで止めず、すべての誤りをまとめて返せるようにする。
    fn attempt(&mut self, action: impl FnOnce(&mut Self) -> Result<()>) {
        if let Err(error) = action(self) {
            self.errors.push(error.to_string());
        }
    }

    fn add(&mut self, addition: &Addition) -> Result<()> {
        let steps = parse_path(&addition.path)?;
        guard(&steps, &addition.path)?;
        let Some((last, parents)) = steps.split_last() else {
            return Ok(());
        };
        let known = generic(&steps);
        let invalid = || {
            Error::msg(format!(
                "{} は増やせません。get_form で「増やせる欄」と like に使える種類を確認してください",
                addition.path
            ))
        };
        if !repeat_paths(self.form)?.contains(&known) {
            return Err(invalid());
        }
        let matches = |e: &Element| {
            addition.like.is_empty() || property_label(e).as_ref() == Some(&addition.like)
        };
        let parent = descend(&mut self.document.root, parents, &self.form.places)
            .ok_or_else(|| unknown_place(&addition.path))?;
        let own: Vec<&Element> = parent.elements().filter(|e| e.name == last.name).collect();
        let source = own
            .get(last.index - 1)
            .filter(|e| matches(e))
            .or_else(|| own.iter().find(|e| matches(e)))
            .map(|e| (*e).clone())
            .or_else(|| {
                self.form
                    .family
                    .samples
                    .iter()
                    .find(|s| s.path == known && matches(&s.element))
                    .map(|s| s.element.clone())
            });
        insert_after_siblings(parent, source.ok_or_else(invalid)?);
        Ok(())
    }

    fn write(&mut self, path: &str, value: &str) -> Result<()> {
        let steps = parse_path(path)?;
        guard(&steps, path)?;
        let path = format_path(&steps);
        let pattern = generic(&steps);
        let field = self
            .form
            .fields
            .iter()
            .find(|f| f.path == path)
            .or_else(|| {
                self.form
                    .fields
                    .iter()
                    .find(|f| parse_path(&f.path).is_ok_and(|s| generic(&s) == pattern))
            });
        if field.is_some_and(is_office_field) {
            return Err(Error::msg(format!(
                "{path} は直接書けません。office_code または service_center_code で指定してください"
            )));
        }
        if field.is_some_and(|f| f.kind == Kind::Hidden) {
            return Err(Error::msg(format!(
                "{path} は編集画面で変更できない欄なので書けません"
            )));
        }
        let mut value = field.map_or_else(|| strip_controls(value), |f| fit(f, value));
        if steps
            .last()
            .is_some_and(|s| AREA_FIELDS.contains(&s.name.as_str()))
        {
            value = value.replace('．', "・");
        }
        self.put(&path, &steps, &value)
    }

    fn put(&mut self, path: &str, steps: &[Step], value: &str) -> Result<()> {
        let target = descend(&mut self.document.root, steps, &self.form.places)
            .ok_or_else(|| unknown_place(path))?;
        // 仲間の様式では見出しでも、この様式では入力欄ということがある。
        let group = format!("{}/", generic(steps));
        let is_group = self.form.field(path).is_none()
            && self.form.places.iter().any(|p| p.starts_with(&group));
        if !target.is_leaf() || is_group {
            return Err(Error::msg(format!(
                "{path} は見出しなので値を書けません。その中の欄を指定してください"
            )));
        }
        target.set_text(value);
        self.written.insert(path.to_owned(), value.to_owned());
        Ok(())
    }

    fn put_all(&mut self, id: &str, value: &str) -> Result<()> {
        for path in paths_with_id(self.form, id) {
            self.put(&path, &parse_path(&path)?, value)?;
        }
        Ok(())
    }

    /// 番号のずれを避けるため、後ろの番号から消す。
    fn remove(&mut self, paths: &[String]) {
        let mut targets = Vec::new();
        for path in paths {
            match parse_path(path).and_then(|s| guard(&s, path).map(|()| s)) {
                Ok(steps) => {
                    if !targets.contains(&steps) {
                        targets.push(steps);
                    }
                }
                Err(error) => self.errors.push(error.to_string()),
            }
        }
        targets.sort_by_key(|s| std::cmp::Reverse(s.iter().map(|x| x.index).collect::<Vec<_>>()));
        for steps in targets {
            let path = format_path(&steps);
            if let Err(error) = remove_one(&mut self.document.root, &steps) {
                self.errors.push(format!("{path}: {error}"));
                continue;
            }
            self.shift_written(&steps);
        }
    }

    /// 消した欄より後ろの番号を 1 つずつ詰める。
    fn shift_written(&mut self, removed: &[Step]) {
        let depth = removed.len() - 1;
        let old = std::mem::take(&mut self.written);
        for (path, value) in old {
            let Ok(mut steps) = parse_path(&path) else {
                continue;
            };
            let same = steps.len() > depth
                && steps[..depth] == removed[..depth]
                && steps[depth].name == removed[depth].name;
            if same && steps[depth].index == removed[depth].index {
                continue;
            }
            if same && steps[depth].index > removed[depth].index {
                steps[depth].index -= 1;
            }
            self.written.insert(format_path(&steps), value);
        }
    }

    /// 元のソフトの `Set_OfficeData` と `Set_ServiceCenterData` と同じ欄へ書く。
    fn set_office(&mut self, offices: &Offices, request: &Request) -> Result<(String, String)> {
        let Some(mut kind) = office_kind(self.form) else {
            if !request.office_code.is_empty() || !request.service_center_code.is_empty() {
                self.errors.push(
                    "この様式には登記所を選ぶ欄がありません。office_code は指定しないでください"
                        .to_owned(),
                );
            }
            return Ok(Default::default());
        };
        if self.form.id == LAND_CERTIFICATE_ID {
            kind = self.certificate_kind(request);
        }
        let mut code = request.office_code.clone();
        if !request.service_center_code.is_empty() {
            let center = match offices.center(kind, &request.service_center_code) {
                Ok(center) => center,
                Err(error) => {
                    self.errors.push(error.to_string());
                    return Ok(Default::default());
                }
            };
            if paths_with_id(self.form, "serviceCenterCode").is_empty() {
                self.errors
                    .push("この様式では証明サービスセンターを選べません".to_owned());
                return Ok(Default::default());
            }
            if !code.is_empty() && code != center.office_code {
                self.errors.push(format!(
                    "{} の証明書は登記所コード {} が受け持ちます。office_code は空にしてください",
                    center.name, center.office_code
                ));
            }
            code = center.office_code.clone();
            self.put_all("uketoriBashoKubun", "サービスセンター")?;
            self.put_all("serviceCenterName", &center.name)?;
            self.put_all("serviceCenterCode", &center.code)?;
        }
        if code.is_empty() {
            return Ok(Default::default());
        }
        let office = match offices.get(kind, &code) {
            Ok(office) => office,
            Err(error) => {
                self.errors.push(error.to_string());
                return Ok(Default::default());
            }
        };
        for (id, value) in [
            ("atesakiToukizyoName", &office.name),
            ("seigyoTeisyutuSakiName", &office.name),
            ("depositPlaceName", &office.name),
            ("atesakiToukizyoCode", &office.code),
            ("seigyoTeisyutuSakiCode", &office.code),
            ("depositPlaceCode", &office.code),
        ] {
            self.put_all(id, value)?;
        }
        if let Some(slot) = self.document.root.find_mut("提出先情報識別") {
            slot.set_text(kind.code());
        }
        Ok((office.code.clone(), office.name.clone()))
    }

    /// 図面が 1 件でもあれば図面、次に地図、どちらも無ければ登記事項の一覧から選ぶ。
    fn certificate_kind(&self, request: &Request) -> OfficeKind {
        let mut kind = OfficeKind::RealEstate;
        for item in self.items() {
            match certificate_code(item, &request.office_code) {
                "03" => return OfficeKind::Drawing,
                "02" => kind = OfficeKind::Map,
                _ => {}
            }
        }
        kind
    }

    fn items(&self) -> impl Iterator<Item = &Element> {
        self.document
            .root
            .elements()
            .flat_map(Element::elements)
            .filter(|e| matches!(e.name.as_str(), "申請物件" | "申請対象"))
    }

    /// 元のソフトなら画面操作に連動して埋まる欄を、同じ規則で埋める。
    fn follow_original(&mut self, offices: &Offices) -> Result<()> {
        let kind = office_kind(self.form);
        let destination = self
            .document
            .root
            .find("宛先登記所")
            .and_then(|e| {
                Some((
                    e.child("登記所コード")?.text(),
                    e.child("宛先登記所名")?.text(),
                ))
            })
            .unwrap_or_default();
        let is_certificate = self.form.id == LAND_CERTIFICATE_ID;
        let mut errors = Vec::new();
        for item in self
            .document
            .root
            .elements_mut()
            .flat_map(Element::elements_mut)
            .filter(|e| matches!(e.name.as_str(), "申請物件" | "申請対象"))
        {
            let identifier = certificate_code(item, &destination.0);
            let Some(office) = item.find_mut("管轄登記所") else {
                continue;
            };
            let code = office.child("管轄登記所コード").map(Element::text);
            let Some(code) = code else { continue };
            let (code, name) = if code.is_empty() {
                destination.clone()
            } else {
                match offices.get(kind.unwrap_or(OfficeKind::RealEstate), &code) {
                    Ok(found) => (found.code.clone(), found.name.clone()),
                    Err(error) => {
                        errors.push(error.to_string());
                        continue;
                    }
                }
            };
            for (slot, value) in [("管轄登記所コード", &code), ("管轄登記所名", &name)]
            {
                if let Some(slot) = office.find_mut(slot) {
                    slot.set_text(value);
                }
            }
            if is_certificate && let Some(slot) = office.find_mut("管轄情報識別") {
                slot.set_text(identifier);
            }
        }
        self.errors.extend(errors);
        self.set_direct_input()
    }

    /// 物件や会社の情報を自分で書くときの入力方法「直接入力」に切り替える。
    /// 「オンライン」のままだと、元のソフトの検索結果しか入れられない欄になる。
    fn set_direct_input(&mut self) -> Result<()> {
        for (switch, section) in [("操作制御", ""), ("他管轄操作制御", "/他管轄物件情報")]
        {
            let path = format!("/{}/制御情報/{switch}", self.document.root.name);
            let touched = self.written.keys().any(|p| p.contains(section));
            let selectable = self.form.field(&path).is_some_and(
                |f| matches!(&f.kind, Kind::Choice(c) if c.iter().any(|x| x == "直接入力")),
            );
            if touched && selectable {
                self.put(&path, &parse_path(&path)?, "直接入力")?;
            }
        }
        Ok(())
    }

    /// 書いた値が、元のソフトの編集画面に本当にそのまま出るかを確かめる。
    /// 画面に出ない値は、本人が確認できず、保存のときに失われるため。
    fn verify(&mut self, shown: &[Field]) {
        for (path, value) in &self.written {
            let Some(field) = shown.iter().find(|f| f.path == *path) else {
                if !value.is_empty() {
                    self.errors
                        .push(format!("{path} は編集画面に表示されない欄なので書けません"));
                }
                continue;
            };
            if url_decode(value) != *value {
                self.errors.push(format!(
                    "{path}: 半角の「+」と、「%41」のように「%」に英数字が続く書き方は、申請用総合ソフトが画面を開くときに別の文字へ変わってしまいます。全角で書くか、別の書き方にしてください"
                ));
                continue;
            }
            let same = |s: &String| tidy(s) == tidy(value);
            let ok = field.shown.iter().any(same) || (value.is_empty() && field.shown.is_empty());
            if !ok {
                let hint = match &field.kind {
                    Kind::Choice(choices) => format!("。選べる値: {}", choices.join(" / ")),
                    _ => String::new(),
                };
                self.errors.push(format!(
                    "{path} に「{value}」を入れても編集画面に反映されません。固定の欄か、関連する選択欄（要否など）を先に変える必要がある欄です{hint}"
                ));
            }
            if let Kind::Choice(choices) = &field.kind
                && ok
                && !value.is_empty()
                && !choices.contains(value)
            {
                self.errors.push(format!(
                    "{path} に「{value}」は選べません。選べる値: {}",
                    choices.join(" / ")
                ));
            }
            for problem in field.rules.violations(value) {
                self.errors.push(format!("{path}: {problem}"));
            }
            let odd = unmappable_chars(value);
            if !odd.is_empty() {
                self.notes.push(format!(
                    "{path} の「{}」は環境によって表示できない文字です。編集画面で正しく見えるか確認してください",
                    odd.iter().collect::<String>()
                ));
            }
        }
    }
}

impl OfficeKind {
    fn code(self) -> &'static str {
        Self::ALL[self as usize].1
    }
}

fn certificate_code(item: &Element, destination: &str) -> &'static str {
    let kind = item
        .child("請求種類")
        .map(Element::text)
        .unwrap_or_default();
    let office = item
        .find("管轄登記所コード")
        .map(Element::text)
        .unwrap_or_default();
    match kind.as_str() {
        "図面" => "03",
        "地図" if office.is_empty() || office == destination => "02",
        "地図" => "03",
        _ => "01",
    }
}

fn guard(steps: &[Step], path: &str) -> Result<()> {
    if is_protected(steps) {
        return Err(Error::msg(format!(
            "{path} は申請用総合ソフトが管理する欄なので変更できません"
        )));
    }
    Ok(())
}

fn unknown_place(path: &str) -> Error {
    Error::msg(format!(
        "{path} という欄はありません。get_form の表記どおりに指定してください（繰り返し欄は add で 1 つずつ増やします）"
    ))
}

fn tidy(text: &str) -> String {
    text.replace("\r\n", "\n")
        .trim_matches(|c: char| c.is_ascii_whitespace())
        .to_owned()
}

/// 選択欄は選択肢の表記に、それ以外は欄の文字種に合わせる。
fn fit(field: &Field, value: &str) -> String {
    match &field.kind {
        Kind::Choice(choices) => choices
            .iter()
            .find(|c| *c == value)
            .or_else(|| {
                let wide = to_full_width(value);
                choices.iter().find(|c| to_full_width(c) == wide)
            })
            .cloned()
            .unwrap_or_else(|| value.to_owned()),
        _ => field.rules.normalize(value),
    }
}

/// 指定の場所まで降りる。この様式で使える欄なら、無い要素を作りながら進む。
fn descend<'a>(
    root: &'a mut Element,
    steps: &[Step],
    places: &HashSet<String>,
) -> Option<&'a mut Element> {
    let (first, rest) = steps.split_first()?;
    if first.name != root.name || first.index != 1 {
        return None;
    }
    let mut current = root;
    let mut path = format!("/{}", first.name);
    for step in rest {
        path.push('/');
        path.push_str(&step.name);
        let count = current.elements().filter(|e| e.name == step.name).count();
        if step.index > count {
            if count > 0 || step.index != 1 || !places.contains(&path) {
                return None;
            }
            current
                .children
                .push(crate::xml::Node::Element(Element::new(&step.name)));
        }
        current = current
            .elements_mut()
            .filter(|e| e.name == step.name)
            .nth(step.index - 1)?;
    }
    Some(current)
}

fn insert_after_siblings(parent: &mut Element, element: Element) {
    let at = parent
        .children
        .iter()
        .rposition(|n| matches!(n, crate::xml::Node::Element(e) if e.name == element.name))
        .map_or(parent.children.len(), |i| i + 1);
    parent
        .children
        .insert(at, crate::xml::Node::Element(element));
}

fn remove_one(root: &mut Element, steps: &[Step]) -> Result<()> {
    let missing = || Error::msg("消す欄が見つかりません");
    let (last, parents) = steps.split_last().ok_or_else(missing)?;
    let parent = descend(root, parents, &HashSet::new()).ok_or_else(missing)?;
    let positions: Vec<usize> = parent
        .children
        .iter()
        .enumerate()
        .filter(|(_, n)| matches!(n, crate::xml::Node::Element(e) if e.name == last.name))
        .map(|(i, _)| i)
        .collect();
    let at = *positions.get(last.index - 1).ok_or_else(missing)?;
    if positions.len() == 1 {
        return Err(Error::msg(
            "最後の 1 つは消せません。不要なら中の欄に空の値を書いてください",
        ));
    }
    parent.children.remove(at);
    Ok(())
}

fn check_title(title: &str, errors: &mut Vec<String>) -> String {
    let title: String = title
        .trim()
        .chars()
        .map(|c| match c {
            '(' => '（',
            ')' => '）',
            ' ' => '\u{3000}',
            other => other,
        })
        .collect();
    let len = title.encode_utf16().count();
    if len == 0 || len > TITLE_MAX {
        errors.push(format!(
            "件名は 1〜{TITLE_MAX} 文字にしてください（今は {len} 文字）"
        ));
    }
    let bad: String = title
        .chars()
        .filter(|c| c.is_control() || "\\/:*?\"<>|".contains(*c))
        .collect();
    if !bad.is_empty() {
        errors.push(format!("件名に使えない文字があります: {bad}"));
    }
    title
}

pub fn normalize_payer(name: &str) -> String {
    to_full_width(name.trim())
        .chars()
        .map(|c| match c {
            'ァ' => 'ア',
            'ィ' => 'イ',
            'ゥ' => 'ウ',
            'ェ' => 'エ',
            'ォ' => 'オ',
            'ッ' => 'ツ',
            'ャ' => 'ヤ',
            'ュ' => 'ユ',
            'ョ' => 'ヨ',
            'ヮ' => 'ワ',
            'ヵ' => 'カ',
            'ヶ' => 'ケ',
            'ａ'..='ｚ' => char::from_u32(c as u32 - 0x20).unwrap_or(c),
            'ぁ'..='ゖ' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
            other => other,
        })
        // ひらがなの小書き文字も上の変換でカナの小書きになるため、もう一度そろえる。
        .map(|c| match c {
            'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ' | 'ッ' | 'ャ' | 'ュ' | 'ョ' => {
                char::from_u32(c as u32 + 1).unwrap_or(c)
            }
            other => other,
        })
        .collect()
}

fn check_payer(name: &str, errors: &mut Vec<String>) -> String {
    let name = normalize_payer(name);
    let len = name.chars().count();
    if len > PAYER_MAX {
        errors.push(format!(
            "納付用の氏名フリガナは {PAYER_MAX} 文字以内にしてください（今は {len} 文字）"
        ));
    }
    let bad: String = name
        .chars()
        .filter(|c| {
            !PAYER_CHARS.contains(*c) && !('０'..='９').contains(c) && !('Ａ'..='Ｚ').contains(c)
        })
        .collect();
    if !bad.is_empty() {
        errors.push(format!(
            "納付用の氏名フリガナに使えない文字があります: {bad}"
        ));
    }
    name
}

impl Checked {
    fn review(&mut self, form: &Form, shown: &[Field], written: &BTreeMap<String, String>) {
        let defaults: HashSet<(String, String)> = form
            .fields
            .iter()
            .flat_map(|f| f.shown.iter().map(|v| (f.path.clone(), tidy(v))))
            .collect();
        for field in shown {
            let Ok(steps) = parse_path(&field.path) else {
                continue;
            };
            if is_protected(&steps) || written.contains_key(&field.path) {
                if field.rules.required && written.get(&field.path).is_some_and(String::is_empty) {
                    self.missing.push(field.path.clone());
                }
                continue;
            }
            let value = field.shown.iter().map(|v| tidy(v)).find(|v| !v.is_empty());
            match value {
                None if field.rules.required => self.missing.push(field.path.clone()),
                None if field.rules.conditional => self.conditional.push(field.path.clone()),
                Some(value) if matches!(field.kind, Kind::Text | Kind::Multiline) => {
                    let sample = defaults.contains(&(field.path.clone(), value.clone()))
                        || steps.iter().any(|s| s.index > 1)
                        || form.field(&field.path).is_none();
                    if sample && !is_office_field(field) && !field.path.contains("/管轄登記所/")
                    {
                        self.untouched.push((field.path.clone(), value));
                    }
                }
                _ => {}
            }
        }
    }

    pub fn is_complete(&self) -> bool {
        self.errors.is_empty() && self.missing.is_empty()
    }

    /// 申請用総合ソフトの「データの取り込み」が読むファイルを作る。
    pub fn package(&self, now: DateTime<Local>) -> Result<Vec<u8>> {
        if !self.errors.is_empty() {
            return Err(Error::msg(format!(
                "直す必要がある点が残っています:\n{}",
                self.errors.join("\n")
            )));
        }
        let id = &self.form_id;
        let folder = "署名・送信";
        let case = archive::write(&[
            ("info.xml".to_owned(), self.info(now).to_xml().into_bytes()),
            (
                format!("{folder}/{id}.xml"),
                self.document.to_xml().into_bytes(),
            ),
            (
                format!("{folder}/index.rdf"),
                self.index.to_xml().into_bytes(),
            ),
            (format!("{folder}/{id}.xsl"), self.display_xsl.clone()),
        ])?;
        let case_name = format!("001{id}.zip");
        let export = tree(
            "export",
            vec![
                leaf("バージョン", "1.0.0.0"),
                leaf("データ種類", "申請データ"),
                tree(
                    "申請データ",
                    vec![
                        leaf("ファイル名", &case_name),
                        leaf("申請番号", ""),
                        leaf("手続ID", id),
                    ],
                ),
            ],
        );
        let export = Document {
            prolog: Vec::new(),
            root: export,
        };
        archive::write(&[
            ("export.xml".to_owned(), export.to_xml().into_bytes()),
            (case_name, case),
        ])
    }

    /// 案件 1 件分の一覧情報。処理状況は必ず「作成中」、申請番号は必ず空にする。
    /// これにより既存の案件を上書きせず、本人が編集画面で確認するまで先へ進めない。
    fn info(&self, now: DateTime<Local>) -> Document {
        let updated = now.format("%Y/%m/%d %H:%M:%S").to_string();
        let category = if self.form_id == PRIOR_NOTICE_ID {
            "4"
        } else {
            "1"
        };
        let fields = [
            ("UketsukeJohoList", ""),
            ("OshiraseList", ""),
            ("ShutokuKobunshoList", ""),
            ("NofuJohoList", ""),
            ("TempuFileList", ""),
            ("TetsuzukiID", self.form_id.as_str()),
            ("ShinseiBango", ""),
            ("ShokaiShinseiBango", ""),
            ("ShoriJokyoKubun", "1"),
            ("NofuJokyoKubun", ""),
            ("Kemmei", self.title.as_str()),
            ("SaishuKoshinNichiji", updated.as_str()),
            ("TotatsuNichiji", ""),
            ("TempuFileUmuFlag", "0"),
            ("ShomeiUmuFlag", "0"),
            ("RenkenDoJuniBango", "0"),
            ("RenkenIshiKakuteiFlag", "1"),
            ("TotatsuTsuchiUmuFlag", "0"),
            ("UketsukeNoOshiraseUmuFlag", "0"),
            ("OshiraseUmuFlag", "0"),
            ("HoseiNoOshiraseUmuFlag", "0"),
            ("KobunshoUmuFlag", "0"),
            ("NofuJohoUmuFlag", "0"),
            ("ShinseisakiTokishoCode", self.office_code.as_str()),
            ("ShinseisakiTokishoMeisho", self.office_name.as_str()),
            ("UketsukeTokisho", ""),
            ("UketsukeNengappi", ""),
            ("UketsukeKekka", ""),
            ("SoshinshaID", ""),
            ("SoshinshaMei", ""),
            ("SoshinNichiji", ""),
            ("ShinseishoKubun", category),
        ];
        let case = fields
            .iter()
            .map(|(name, value)| leaf(name, value))
            .collect();
        Document {
            prolog: Vec::new(),
            root: tree("info", vec![tree("ShinseiAnken", case)]),
        }
    }

    pub fn save(&self, dir: &Path, now: DateTime<Local>) -> Result<PathBuf> {
        let bytes = self.package(now)?;
        std::fs::create_dir_all(dir).context("下書きの保存先を作れません")?;
        let stem = format!("{}_{}", now.format("%Y%m%d_%H%M%S"), self.form_id);
        for serial in 1.. {
            let name = if serial == 1 {
                format!("{stem}.zip")
            } else {
                format!("{stem}_{serial}.zip")
            };
            let path = dir.join(name);
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut file) => {
                    use std::io::Write;
                    file.write_all(&bytes).context("下書きを保存できません")?;
                    return Ok(path);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e).context("下書きを保存できません"),
            }
        }
        unreachable!("番号は必ず見つかる")
    }
}

fn leaf(name: &str, value: &str) -> Element {
    let mut element = Element::new(name);
    element.set_text(value);
    element
}

fn tree(name: &str, children: Vec<Element>) -> Element {
    let mut element = Element::new(name);
    element.children = children
        .into_iter()
        .map(crate::xml::Node::Element)
        .collect();
    element
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 納付用フリガナをそろえる() {
        let cases = [
            ("ほうむ たろう", "ホウム　タロウ"),
            ("ﾎｳﾑ ｼｮｳｼﾞ(ｶ", "ホウム　シヨウジ（カ"),
            ("キャッスル", "キヤツスル"),
            ("きゃっする", "キヤツスル"),
            ("abc1", "ＡＢＣ１"),
        ];
        for (input, expected) in cases {
            let mut errors = Vec::new();
            assert_eq!(check_payer(input, &mut errors), expected, "{input}");
            assert!(errors.is_empty(), "{input}: {errors:?}");
        }
        let mut errors = Vec::new();
        check_payer("法務太郎", &mut errors);
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn 件名を点検する() {
        for (title, count) in [
            ("見本(1) 申請", 0),
            ("", 1),
            ("a/b", 1),
            (&"あ".repeat(31), 1),
        ] {
            let mut errors = Vec::new();
            check_title(title, &mut errors);
            assert_eq!(errors.len(), count, "{title}");
        }
    }

    #[test]
    fn 管理された欄は書けない() {
        let cases = [
            ("/登記申請書/申請情報/手続ID", true),
            ("/登記申請書/補正元委任状/x", true),
            ("/登記申請書/制御情報/提出先コード", true),
            ("/登記申請書/制御情報/操作制御", true),
            ("/申請書/申請内容/提出先情報識別", true),
            ("/登記申請書/申請書情報/申請人情報/氏名", false),
        ];
        for (path, expected) in cases {
            assert_eq!(is_protected(&parse_path(path).unwrap()), expected, "{path}");
        }
    }
}
