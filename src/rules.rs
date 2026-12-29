//! 様式の `valcheck` 属性（入力規則）の解釈と、全角・半角の変換。

pub mod case_info;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Charset {
    /// 全角のみ（改行は可）
    Full,
    /// 全角数字のみ
    FullDigits,
    /// 半角数字のみ
    HalfDigits,
    /// 半角のみ
    Half,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rules {
    pub required: bool,
    pub conditional: bool,
    pub charset: Option<Charset>,
    pub fixed_len: Option<usize>,
    pub max_len: Option<usize>,
    pub range: Option<(u64, u64)>,
}

impl Rules {
    pub fn parse(valcheck: &str, maxlength: Option<&str>) -> Self {
        let mut rules = Self::default();
        for code in valcheck.split(',').map(str::trim) {
            let mut parts = code.split('_');
            let head = parts.next().unwrap_or_default();
            let mut number = || parts.next().and_then(|n| n.parse::<usize>().ok());
            match head {
                "m" => rules.required = true,
                "subM" => rules.conditional = true,
                "z" | "zkana" | "zFur" | "zEij" => rules.charset = Some(Charset::Full),
                "zn" | "zNum" => rules.charset = Some(Charset::FullDigits),
                "h" => rules.charset = Some(Charset::HalfDigits),
                "hStr" | "hmStr" | "hUpperStr" | "madr" => rules.charset = Some(Charset::Half),
                "fix" => rules.fixed_len = number(),
                "mx" => rules.max_len = number(),
                "r" => {
                    if let (Some(low), Some(high)) = (number(), number()) {
                        rules.range = Some((low as u64, high as u64));
                    }
                }
                // k（選択値）・v（非互換文字）・d（日付）などは元のソフトの「チェック」に任せる。
                _ => {}
            }
        }
        if rules.max_len.is_none() {
            rules.max_len = maxlength.and_then(|n| n.parse().ok());
        }
        rules
    }

    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if self.required {
            parts.push("必須".to_owned());
        } else if self.conditional {
            parts.push("条件により必須".to_owned());
        }
        if let Some(charset) = self.charset {
            parts.push(
                match charset {
                    Charset::Full => "全角",
                    Charset::FullDigits => "全角数字",
                    Charset::HalfDigits => "半角数字",
                    Charset::Half => "半角",
                }
                .to_owned(),
            );
        }
        if let Some(n) = self.fixed_len {
            parts.push(format!("ちょうど{n}文字"));
        }
        if let Some(n) = self.max_len {
            parts.push(format!("{n}文字以内"));
        }
        if let Some((low, high)) = self.range {
            parts.push(format!("{low}〜{high}"));
        }
        parts.join("・")
    }

    /// 入力欄に合わせて全角・半角をそろえる。
    pub fn normalize(&self, value: &str) -> String {
        let value = strip_controls(value);
        match self.charset {
            Some(Charset::Full | Charset::FullDigits) => to_full_width(&value),
            Some(Charset::HalfDigits | Charset::Half) => to_half_width(&value),
            None => value,
        }
    }

    /// 規則に合わない点。空の値は「未入力」として別に扱う。
    pub fn violations(&self, value: &str) -> Vec<String> {
        let mut found = Vec::new();
        if value.is_empty() {
            return found;
        }
        let ok = match self.charset {
            None => true,
            Some(Charset::Full) => value.chars().all(is_full_width),
            Some(Charset::FullDigits) => value.chars().all(|c| ('０'..='９').contains(&c)),
            Some(Charset::HalfDigits) => value.chars().all(|c| c.is_ascii_digit()),
            Some(Charset::Half) => value.is_ascii(),
        };
        if !ok {
            found.push(format!("使えない文字種です（{}）", self.describe()));
        }
        // 元の画面は JavaScript の length で数えるので UTF-16 単位で数える。
        let len = value.encode_utf16().count();
        if self.fixed_len.is_some_and(|n| n != len) || self.max_len.is_some_and(|n| len > n) {
            found.push(format!("{len}文字あります（{}）", self.describe()));
        }
        if let Some((low, high)) = self.range
            && !value
                .parse::<u64>()
                .is_ok_and(|n| (low..=high).contains(&n))
        {
            found.push(format!("{low}〜{high} の範囲で入力してください"));
        }
        found
    }
}

/// 元のソフトが保存時に取り除く制御文字を、先に取り除く（`Utility.RemoveSeigyoMoji` 0x46d958）。
pub fn strip_controls(value: &str) -> String {
    value
        .replace("\r\n", "\n")
        .chars()
        .filter(|c| !c.is_ascii_control() || matches!(c, '\n' | '\r'))
        .collect()
}

/// 元のソフトは画面を開く直前に HTML 全体へ URL 復号をかける（`Utility.XmlToHtml` 0x468bd0）。
/// 値の中の半角「+」は空白に、「%41」のような並びは別の文字に変わる。
pub fn url_decode(text: &str) -> String {
    let hex = |range: std::ops::Range<usize>| {
        text.get(range)
            .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|h| u32::from_str_radix(h, 16).ok())
    };
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if bytes.get(i + 1) == Some(&b'u')
                && let Some(code) = hex(i + 2..i + 6)
            {
                let c = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
                out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                i += 6;
                continue;
            }
            if let Some(byte) = hex(i + 1..i + 3) {
                out.push(byte as u8);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 元の様式スクリプトの `Zenkaku` 関数と同じ判定。
fn is_full_width(c: char) -> bool {
    let code = c as u32;
    if c == '\n' || c == '\r' {
        return true;
    }
    if (0x80..=0x9f).contains(&code) || (0xff61..=0xff9f).contains(&code) {
        return false;
    }
    code >= 256 || matches!(c, '±' | '×' | '÷' | '§' | '¨' | '°' | '´' | '¶')
}

pub fn to_full_width(value: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let mut out = String::with_capacity(value.len());
    let mut kana = String::new();
    // 濁点・半濁点が離れている半角カナは、まとめて変換して 1 文字に合成する。
    let flush = |kana: &mut String, out: &mut String| {
        out.extend(kana.nfkc());
        kana.clear();
    };
    for c in value.chars() {
        if ('\u{ff61}'..='\u{ff9f}').contains(&c) {
            kana.push(c);
            continue;
        }
        flush(&mut kana, &mut out);
        out.push(match c {
            ' ' => '\u{3000}',
            '!'..='~' => char::from_u32(c as u32 + 0xfee0).unwrap_or(c),
            '¥' => '￥',
            other => jis_variant(other),
        });
    }
    flush(&mut kana, &mut out);
    out
}

pub fn to_half_width(value: &str) -> String {
    value
        .chars()
        .map(|c| match c {
            '\u{3000}' => ' ',
            '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            '−' | '‐' => '-',
            other => other,
        })
        .collect()
}

/// 見た目は同じでも Windows の Shift_JIS に無い記号を、ある方へ寄せる。
fn jis_variant(c: char) -> char {
    match c {
        '\u{2212}' => '－',
        '\u{301c}' => '～',
        '\u{2016}' => '∥',
        other => other,
    }
}

/// Windows の Shift_JIS で表せない文字（元のソフトでは外字扱いになり得る）。
pub fn unmappable_chars(value: &str) -> Vec<char> {
    let mut found: Vec<char> = Vec::new();
    for c in value.chars() {
        let mut buffer = [0; 4];
        let (_, _, bad) = encoding_rs::SHIFT_JIS.encode(c.encode_utf8(&mut buffer));
        if bad && !found.contains(&c) {
            found.push(c);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 規則を読み取る() {
        let cases = [
            ("m,z,mx_63", "必須・全角・63文字以内"),
            ("subM,h,fix_13", "条件により必須・半角数字・ちょうど13文字"),
            ("m,h,r_1_99", "必須・半角数字・1〜99"),
            ("zn,fix_3", "全角数字・ちょうど3文字"),
            ("k", ""),
        ];
        for (code, expected) in cases {
            assert_eq!(Rules::parse(code, None).describe(), expected, "{code}");
        }
        assert_eq!(Rules::parse("h", Some("11")).max_len, Some(11));
    }

    #[test]
    fn 全角半角をそろえる() {
        assert_eq!(to_full_width("霞が関1-2-3 ﾋﾞﾙA"), "霞が関１－２－３　ビルＡ");
        assert_eq!(to_full_width("１−２〜３"), "１－２～３");
        assert_eq!(to_half_width("０１２３"), "0123");
    }

    #[test]
    fn 画面を開くときの復号をまねる() {
        let cases = [
            ("a+b@example.jp", "a b@example.jp"),
            ("%41%E7%99%BB", "A登"),
            ("%u767B", "登"),
            ("100%", "100%"),
            ("5%増", "5%増"),
            ("%+1", "% 1"),
            ("１＋２％", "１＋２％"),
        ];
        for (input, expected) in cases {
            assert_eq!(url_decode(input), expected, "{input}");
        }
    }

    #[test]
    fn 保存で消える制御文字を先に取り除く() {
        assert_eq!(strip_controls("甲\t乙\u{7f}\r\n丙"), "甲乙\n丙");
    }

    #[test]
    fn 違反を見つける() {
        let cases = [
            ("m,h,r_1_99", "100", 1),
            ("m,h,r_1_99", "5", 0),
            ("z", "abc", 1),
            ("z", "全角\n文字", 0),
            ("h,fix_13", "123", 1),
            ("z", "", 0),
        ];
        for (code, value, count) in cases {
            assert_eq!(
                Rules::parse(code, None).violations(value).len(),
                count,
                "{code} {value}"
            );
        }
    }

    #[test]
    fn 表せない文字を見つける() {
        assert_eq!(unmappable_chars("髙橋𠮷𠮷"), vec!['𠮷']);
    }
}
