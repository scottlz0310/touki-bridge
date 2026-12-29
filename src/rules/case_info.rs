//! 案件の件名と納付用の氏名フリガナの入力規則。

use super::to_full_width;

/// 元のソフトの件名の上限（`SC_02_F202.InitializeComponent` 0x4b8a98 の `textBoxKemmei`）。
pub const TITLE_MAX: usize = 30;
/// 元のソフトの納付用の氏名フリガナの上限（同 `textBoxShimeiHojinDantaimei`）。
pub const PAYER_MAX: usize = 24;
/// 使える文字は `SC_02_F202ViewData.ShimeiHojinDantaimeiCustomValidator` 0x4e1a68 と同じ。
const PAYER_CHARS: &str = "アイウエオカガキギクグケゲコゴサザシジスズセゼソゾタダチヂツヅテデトドナニヌネノハバパヒビピフブプヘベペホボポマミムメモヤユヨラリルレロワヲンヴ「」￥，．（）－ー／\u{3000}";

pub(crate) fn check_title(title: &str, errors: &mut Vec<String>) -> String {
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
            'ａ'..='ｚ' => char::from_u32(c as u32 - 0x20).unwrap_or(c),
            'ぁ'..='ゖ' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
            other => other,
        })
        // ひらがなの小書き文字もそろうように、カナへ変えた後で大きい文字に直す。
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
            other => other,
        })
        .collect()
}

pub(crate) fn check_payer(name: &str, errors: &mut Vec<String>) -> String {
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
            ("ぁぃぅぇぉっゃゅょゎゕゖ", "アイウエオツヤユヨワカケ"),
            ("ァィゥェォッャュョヮヵヶ", "アイウエオツヤユヨワカケ"),
            ("ｧｨｩｪｫｯｬｭｮ", "アイウエオツヤユヨ"),
            ("ゔ", "ヴ"),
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
    fn 件名の記号をそろえ文字数の境界を守る() {
        let longest = "あ".repeat(30);
        for (title, expected, errors_expected) in [
            (" 見本(1) 申請 ", "見本（1）　申請", vec![]),
            (longest.as_str(), longest.as_str(), vec![]),
            (
                "",
                "",
                vec!["件名は 1〜30 文字にしてください（今は 0 文字）"],
            ),
            ("a/b", "a/b", vec!["件名に使えない文字があります: /"]),
        ] {
            let mut errors = Vec::new();
            assert_eq!(check_title(title, &mut errors), expected, "{title}");
            assert_eq!(errors, errors_expected, "{title}");
        }
        // 元のソフトに合わせ、UTF-16 単位で数える。
        for (count, valid) in [(15, true), (16, false)] {
            let mut errors = Vec::new();
            check_title(&"𠮷".repeat(count), &mut errors);
            assert_eq!(errors.is_empty(), valid, "{count}");
        }
    }

    #[test]
    fn 納付用フリガナの文字数の境界を守る() {
        for (count, expected) in [
            (0, vec![]),
            (24, vec![]),
            (
                25,
                vec!["納付用の氏名フリガナは 24 文字以内にしてください（今は 25 文字）"],
            ),
        ] {
            let mut errors = Vec::new();
            check_payer(&"ア".repeat(count), &mut errors);
            assert_eq!(errors, expected, "{count}");
        }
    }
}
