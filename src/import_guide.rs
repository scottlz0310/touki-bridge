//! 下書きを申請用総合ソフトへ取り込む手順。画面にも AI への返答にも同じ文を使う。

use std::fmt::Write as _;

pub const IMPORT_STEPS: [&str; 5] = [
    "申請用総合ソフトを開き、メニューの「ファイル」から「データの取り込み」を選びます。",
    "①で「申請データ一式」を選び、②の「参照」で下書きファイルを指定します。",
    "③の「データの取り込み」を押し、確認の画面で「OK」を押します。",
    "一覧に増えた「作成中」の行を選んで「編集」を開き、内容をすべて見直します。",
    "正しければ「完了」を押します。添付・署名・送信・納付は、続けてご自身で行ってください。",
];

pub fn how_to_import() -> String {
    let mut out = String::from("取り込みの手順（本人が操作します）:\n");
    for (index, step) in IMPORT_STEPS.iter().enumerate() {
        let _ = writeln!(out, "{}. {step}", index + 1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 取り込みの手順を番号つきで返す() {
        assert_eq!(
            how_to_import(),
            "取り込みの手順（本人が操作します）:
1. 申請用総合ソフトを開き、メニューの「ファイル」から「データの取り込み」を選びます。
2. ①で「申請データ一式」を選び、②の「参照」で下書きファイルを指定します。
3. ③の「データの取り込み」を押し、確認の画面で「OK」を押します。
4. 一覧に増えた「作成中」の行を選んで「編集」を開き、内容をすべて見直します。
5. 正しければ「完了」を押します。添付・署名・送信・納付は、続けてご自身で行ってください。
"
        );
    }

    #[test]
    fn 取り込みの手順は_readme_と同じ文にする() {
        let steps = how_to_import();
        let (_, steps) = steps.split_once('\n').unwrap();
        let readme = include_str!("../README.md").replace("\r\n", "\n");
        assert!(readme.contains(steps), "{steps}");
    }
}
