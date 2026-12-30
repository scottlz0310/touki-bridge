//! インストール済みの申請用総合ソフトを探す。読むだけで、書き込みは一切しない。

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::archive::decode_text;
use crate::error::{Error, IoContext, Result};

pub const EXE_NAME: &str = "ShinseiyoSogoSoft.exe";
const FORMS_INDEX: &str = "様式/申請書分類.xml";

#[derive(Debug, Clone)]
pub struct Install {
    pub dir: PathBuf,
    pub version: String,
}

impl Install {
    pub fn find() -> Result<Self> {
        let base = dirs::data_local_dir()
            .ok_or_else(|| Error::msg("ユーザーのフォルダーが分かりません"))?
            .join("Apps")
            .join("2.0");
        Self::newest_in(&base)
    }

    /// 更新のたびにフォルダー名が変わるため、毎回探して最も新しいものを使う。
    fn newest_in(base: &Path) -> Result<Self> {
        let mut found: Vec<(SystemTime, PathBuf)> = Vec::new();
        for level1 in subdirs(base) {
            for level2 in subdirs(&level1) {
                for dir in subdirs(&level2) {
                    if let Some(time) = installed_at(&dir) {
                        found.push((time, dir));
                    }
                }
            }
        }
        found.sort();
        let (_, dir) = found.pop().ok_or_else(|| {
            Error::msg(
                "申請用総合ソフトが見つかりません。先に申請用総合ソフトをインストールしてください",
            )
        })?;
        Ok(Self::at(dir))
    }

    pub fn at(dir: PathBuf) -> Self {
        let version = std::fs::read_to_string(dir.join(format!("{EXE_NAME}.config")))
            .ok()
            .and_then(|text| version_text(&text))
            .unwrap_or_else(|| "版不明".to_owned());
        Self { dir, version }
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.dir.join(relative)
    }

    /// 同梱の文書を読む。文字コードは UTF-8 と Shift_JIS が混在している。
    pub fn read_text(&self, relative: &str) -> Result<String> {
        let bytes = std::fs::read(self.path(relative))
            .context(format!("申請用総合ソフトの {relative} を読めません"))?;
        Ok(decode_text(&bytes))
    }

    /// スタートメニューにある正規の起動用ショートカット。
    pub fn shortcut() -> Option<PathBuf> {
        let path = shortcut_in(&dirs::config_dir()?);
        path.is_file().then_some(path)
    }
}

/// explorer は「/」の混ざった場所を渡すとドキュメントを開いてしまうため、要素ごとにつなぐ。
fn shortcut_in(config: &Path) -> PathBuf {
    [
        "Microsoft",
        "Windows",
        "Start Menu",
        "Programs",
        "法務省",
        "申請用総合ソフト.appref-ms",
    ]
    .iter()
    .fold(config.to_path_buf(), |path, part| path.join(part))
}

fn installed_at(dir: &Path) -> Option<SystemTime> {
    if !dir.join(FORMS_INDEX).is_file() {
        return None;
    }
    dir.join(EXE_NAME).metadata().ok()?.modified().ok()
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default()
}

fn version_text(config: &str) -> Option<String> {
    let rest = config.split("name=\"VersionText\"").nth(1)?;
    let value = rest.split("<value>").nth(1)?.split("</value>").next()?;
    Some(value.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn 設定ファイルから版を読む() {
        let text = "<setting name=\"VersionText\" serializeAs=\"String\">\n<value>9.4C</value>";
        assert_eq!(version_text(text).as_deref(), Some("9.4C"));
        assert_eq!(version_text("<x/>"), None);
    }

    #[cfg(windows)]
    #[test]
    fn 起動用ショートカットの場所に斜線を混ぜない() {
        let path = shortcut_in(Path::new(r"C:\設定"));
        assert_eq!(
            path.to_str(),
            Some(
                r"C:\設定\Microsoft\Windows\Start Menu\Programs\法務省\申請用総合ソフト.appref-ms"
            )
        );
    }

    #[test]
    fn 様式のそろったもののうち最も新しいものを選ぶ() {
        let base = std::env::temp_dir().join(format!("touki-install-{}", std::process::id()));
        assert!(Install::newest_in(&base).is_err(), "フォルダーが無い");
        let put = |place: &str, day: u64, forms: bool| {
            let dir = base.join(place);
            std::fs::create_dir_all(dir.join("様式")).unwrap();
            if forms {
                std::fs::write(dir.join(FORMS_INDEX), "").unwrap();
            }
            let time = SystemTime::UNIX_EPOCH + Duration::from_secs(day * 86_400);
            let exe = std::fs::File::create(dir.join(EXE_NAME)).unwrap();
            exe.set_modified(time).unwrap();
        };
        put("a/b/様式なし", 9, false);
        put("a/浅い", 9, true);
        assert!(Install::newest_in(&base).is_err(), "使えるものが無い");

        // 名前の順と新しさの順をずらしておく。
        put("a/b/z", 1, true);
        put("a/c/m", 3, true);
        put("d/e/a", 2, true);
        let found = Install::newest_in(&base).unwrap();
        std::fs::remove_dir_all(&base).unwrap();
        assert_eq!(found.dir, base.join("a").join("c").join("m"));
        assert_eq!(found.version, "版不明");
    }
}
