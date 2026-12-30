//! 下書きの組み立てと点検。

mod linked;
mod package;
mod reflect;

use std::collections::{BTreeMap, HashSet};

pub use linked::{is_office_field, office_kind};

use crate::catalog::Catalog;
use crate::error::{Error, Result};
use crate::form::access::{guard, repeat_paths};
use crate::form::{
    Field, Form, FormLibrary, Kind, Step, format_path, generic, parse_path, property_label,
};
use crate::offices::Offices;
use crate::rules::case_info::{check_payer, check_title};
use crate::rules::{strip_controls, to_full_width};
use crate::xml::{Document, Element};

/// 元のソフトが保存時に「．」を「・」へ直す欄（`SC_02_F202.ReplaceChuten` 0x4b2498）。
const AREA_FIELDS: [&str; 4] = ["地積", "床面積", "他管轄地積", "他管轄床面積"];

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
}

fn unknown_place(path: &str) -> Error {
    Error::msg(format!(
        "{path} という欄はありません。get_form の表記どおりに指定してください（繰り返し欄は add で 1 つずつ増やします）"
    ))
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

impl Checked {
    pub fn is_complete(&self) -> bool {
        self.errors.is_empty() && self.missing.is_empty()
    }
}
