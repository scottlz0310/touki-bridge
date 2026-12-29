//! 作った下書きの一覧と、いま選んでいるもの。

use std::path::{Path, PathBuf};

use crate::error::{IoContext, Result};
use crate::export_reader::{self, Case};
use crate::settings::drafts_dir;

const LIST_LIMIT: usize = 30;

pub struct Draft {
    pub path: PathBuf,
    pub case: Case,
}

pub struct DraftList {
    /// 指定が無ければ標準の保存先を使う。
    dir: Option<PathBuf>,
    items: Vec<Draft>,
    selected: usize,
    problem: Option<String>,
}

impl DraftList {
    pub fn new(dir: Option<PathBuf>) -> Self {
        let mut list = Self {
            dir,
            items: Vec::new(),
            selected: 0,
            problem: None,
        };
        list.reload();
        list
    }

    pub fn items(&self) -> &[Draft] {
        &self.items
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn select(&mut self, index: usize) {
        self.selected = index;
    }

    /// 直近の操作で起きた問題。
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn set_problem(&mut self, problem: Option<String>) {
        self.problem = problem;
    }

    pub fn reload(&mut self) {
        let keep = self.items.get(self.selected).map(|d| d.path.clone());
        let newest = self.items.first().map(|d| d.path.clone());
        let dir = self.dir.clone().map_or_else(drafts_dir, Ok);
        match dir.and_then(|dir| load(&dir)) {
            Ok((items, problems)) => {
                self.items = items;
                self.problem = (!problems.is_empty()).then(|| problems.join("\n"));
            }
            Err(error) => self.problem = Some(error.to_string()),
        }
        // 新しい下書きができたらそれを、変わりなければ見ていたものを選ぶ。
        let grew = self.items.first().map(|d| d.path.clone()) != newest;
        self.selected = keep
            .filter(|_| !grew)
            .and_then(|path| self.items.iter().position(|d| d.path == path))
            .unwrap_or_default();
    }
}

/// 読めないファイルがあっても残りは表示し、読めなかった理由を添えて返す。
fn load(dir: &Path) -> Result<(Vec<Draft>, Vec<String>)> {
    if !dir.is_dir() {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(dir).context("下書きのフォルダーを開けません")? {
        let path = entry.context("下書きのフォルダーを読めません")?.path();
        if path.extension().is_some_and(|e| e == "zip") {
            paths.push(path);
        }
    }
    // 名前が作成日時で始まるので、名前の逆順が新しい順になる。
    paths.sort_by(|a, b| b.cmp(a));
    let mut items = Vec::new();
    let mut problems = Vec::new();
    for path in paths.into_iter().take(LIST_LIMIT) {
        match export_reader::read_draft(&path) {
            Ok(case) => items.push(Draft { path, case }),
            Err(error) => problems.push(format!("{}: {error}", path.display())),
        }
    }
    Ok((items, problems))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::write;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("touki-{name}-{}", std::process::id()));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn put(&self, name: &str, bytes: &[u8]) {
            std::fs::write(self.0.join(name), bytes).unwrap();
        }

        fn remove(&self, name: &str) {
            std::fs::remove_file(self.0.join(name)).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// `outer` は書き出しファイル側、`inner` は案件側の申請番号。
    fn export(count: usize, outer: &str, inner: &str, status: &str) -> Vec<u8> {
        let info = format!(
            "<info><ShinseiAnken><TetsuzukiID>ID</TetsuzukiID><ShinseiBango>{inner}</ShinseiBango><ShoriJokyoKubun>{status}</ShoriJokyoKubun></ShinseiAnken></info>"
        );
        let case = write(&[
            ("info.xml".into(), info.into_bytes()),
            ("署名・送信/ID.xml".into(), b"<form/>".to_vec()),
        ])
        .unwrap();
        let mut entries = Vec::new();
        let mut export = String::from("<export><データ種類>申請データ</データ種類>");
        for i in 0..count {
            export.push_str(&format!("<申請データ><ファイル名>{i}.zip</ファイル名><申請番号>{outer}</申請番号></申請データ>"));
            entries.push((format!("{i}.zip"), case.clone()));
        }
        export.push_str("</export>");
        entries.push(("export.xml".into(), export.into_bytes()));
        write(&entries).unwrap()
    }

    fn draft() -> Vec<u8> {
        export(1, "", "", "1")
    }

    fn names(list: &DraftList) -> Vec<String> {
        list.items()
            .iter()
            .map(|d| d.path.file_stem().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn フォルダーが無ければ問題なしの空の一覧にする() {
        let list = DraftList::new(Some(std::env::temp_dir().join("touki-存在しない")));
        assert!(list.items().is_empty());
        assert_eq!(list.problem(), None);
    }

    #[test]
    fn 読めないファイルがあっても残りを出し読めるようになれば知らせを消す() {
        let folder = Folder::new("drafts");
        folder.put("a.zip", &draft());
        folder.put("b.zip", b"broken");
        folder.put("c.txt", b"ignored");
        let mut list = DraftList::new(Some(folder.0.clone()));
        assert_eq!(names(&list), ["a"]);
        let problem = list.problem().unwrap();
        assert!(problem.contains("b.zip") && !problem.contains("c.txt"));

        folder.put("b.zip", &draft());
        list.reload();
        assert_eq!(names(&list), ["b", "a"]);
        assert_eq!(list.problem(), None);
    }

    #[test]
    fn 番号のない作成中の単一案件だけに絞る() {
        let folder = Folder::new("list");
        for (name, count, outer, inner, status) in [
            ("draft", 1, "", "", "1"),
            ("multi", 2, "", "", "1"),
            ("outer", 1, "123", "", "1"),
            ("inner", 1, "", "123", "1"),
            ("done", 1, "", "", "2"),
        ] {
            let bytes = export(count, outer, inner, status);
            assert_eq!(export_reader::parse(&bytes).unwrap().len(), count);
            folder.put(&format!("{name}.zip"), &bytes);
        }
        let list = DraftList::new(Some(folder.0.clone()));
        assert_eq!(names(&list), ["draft"]);
        assert_eq!(list.problem().unwrap().lines().count(), 4);
    }

    #[test]
    fn 新しい下書きができたら選び変わりなければ見ていたものを保つ() {
        let folder = Folder::new("select");
        for name in ["1.zip", "2.zip", "3.zip"] {
            folder.put(name, &draft());
        }
        let mut list = DraftList::new(Some(folder.0.clone()));
        let chosen = |list: &DraftList| names(list)[list.selected()].clone();
        assert_eq!(chosen(&list), "3");

        list.select(2);
        list.reload();
        assert_eq!(chosen(&list), "1");

        folder.remove("2.zip");
        list.reload();
        assert_eq!(chosen(&list), "1", "間のものが消えても選択は動かない");

        folder.put("4.zip", &draft());
        list.reload();
        assert_eq!(chosen(&list), "4");

        list.select(2);
        folder.remove("1.zip");
        list.reload();
        assert_eq!(chosen(&list), "4", "見ていたものが消えたら先頭に戻る");
    }
}
