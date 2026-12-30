//! 利用者や AI が値を書ける欄かどうかの判定。書込を断るときと、欄の一覧を見せるときの両方で使う。

use super::is_office_field;
use crate::error::{Error, Result};
use crate::form::access::guard;
use crate::form::{Field, Kind, Step, format_path};

/// 書けない欄なら、その理由を返す。`field` は、編集画面にその場所の欄があるときに渡す。
pub fn check_writable(path: &str, steps: &[Step], field: Option<&Field>) -> Result<()> {
    guard(steps, path)?;
    let path = format_path(steps);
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form::parse_path;
    use crate::rules::Rules;

    #[test]
    fn 書けない欄は理由ごとに断る() {
        for (path, kind, id, reason) in [
            ("/申請書/本文/氏名", Kind::Text, "", None),
            ("/申請書/本文/管轄登記所/管轄登記所名", Kind::Text, "", None),
            (
                "/申請書/制御情報/操作制御",
                Kind::Text,
                "",
                Some("申請用総合ソフトが管理する欄"),
            ),
            (
                "/申請書/宛先登記所/登記所コード",
                Kind::Hidden,
                "atesakiToukizyoCode",
                Some("office_code または service_center_code"),
            ),
            (
                "/申請書/本文/要否",
                Kind::Hidden,
                "",
                Some("編集画面で変更できない欄"),
            ),
        ] {
            let field = Field {
                path: path.to_owned(),
                kind,
                rules: Rules::default(),
                hint: String::new(),
                ids: vec![id.to_owned()],
                repeats: Vec::new(),
                shown: Vec::new(),
            };
            let result = check_writable(path, &parse_path(path).unwrap(), Some(&field));
            match reason {
                Some(reason) => {
                    let error = result.unwrap_err().to_string();
                    assert!(error.starts_with(path) && error.contains(reason), "{error}");
                }
                None => assert!(result.is_ok(), "{path}"),
            }
        }
    }
}
