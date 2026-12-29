//! 編集画面に出る内容との突き合わせ。書いた値の反映と、未入力・見本のままの欄を調べる。

use std::collections::{BTreeMap, HashSet};

use super::{Checked, Editor, is_office_field};
use crate::form::access::is_protected;
use crate::form::{Field, Form, Kind, parse_path};
use crate::rules::{unmappable_chars, url_decode};

impl Editor<'_> {
    /// 書いた値が、元のソフトの編集画面に本当にそのまま出るかを確かめる。
    /// 画面に出ない値は、本人が確認できず、保存のときに失われるため。
    pub(super) fn verify(&mut self, shown: &[Field]) {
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

impl Checked {
    pub(super) fn review(
        &mut self,
        form: &Form,
        shown: &[Field],
        written: &BTreeMap<String, String>,
    ) {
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
}

fn tidy(text: &str) -> String {
    text.replace("\r\n", "\n")
        .trim_matches(|c: char| c.is_ascii_whitespace())
        .to_owned()
}
