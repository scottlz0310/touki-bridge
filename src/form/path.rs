//! 様式の中の場所の書き方（`/登記申請書/申請書情報/申請物件[2]`）。

use crate::error::{Error, Result};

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
    fn 場所を区切りごとに読み_番号を落とした型にできる() {
        let steps = parse_path("/甲/乙[12]/丙").unwrap();
        let parts: Vec<_> = steps.iter().map(|s| (&*s.name, s.index)).collect();
        assert_eq!(parts, [("甲", 1), ("乙", 12), ("丙", 1)]);
        assert_eq!(format_path(&steps), "/甲/乙[12]/丙");
        assert_eq!(generic(&steps), "/甲/乙/丙");
        assert_eq!(
            parse_path("/甲/乙[2").unwrap_err().to_string(),
            "場所の書き方が正しくありません: /甲/乙[2"
        );
    }
}
