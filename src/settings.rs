//! アプリの設定と、保存先の場所。設定に会話や申請の内容は含めない。

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::error::{Error, IoContext, Result};

pub fn app_dir() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .ok_or_else(|| Error::msg("設定の保存先が分かりません"))?
        .join("touki-bridge"))
}

/// 下書きの標準の保存先。
pub fn drafts_dir() -> Result<PathBuf> {
    Ok(dirs::document_dir()
        .ok_or_else(|| Error::msg("ドキュメントフォルダーが分かりません"))?
        .join("申請ブリッジ")
        .join("下書き"))
}

/// 入力内容が Claude へ送られることへの同意。
pub struct Consent {
    /// 設定の保存先。分からなければ、同意はこの起動の間だけ有効。
    dir: Option<PathBuf>,
    given: bool,
}

impl Consent {
    pub fn load(dir: Option<PathBuf>) -> Self {
        let given = dir
            .as_deref()
            .and_then(|dir| std::fs::read_to_string(dir.join("settings.json")).ok())
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .is_some_and(|v| v["consented"] == true);
        Self { dir, given }
    }

    pub fn given(&self) -> bool {
        self.given
    }

    /// 保存に失敗しても、本人は同意しているので、この起動の間は有効にする。
    pub fn give(&mut self) -> Result<()> {
        self.given = true;
        self.dir.as_deref().map_or(Ok(()), save_consent)
    }
}

fn save_consent(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).context("設定の保存先を作れません")?;
    std::fs::write(
        dir.join("settings.json"),
        json!({"consented": true}).to_string(),
    )
    .context("設定を保存できません")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 下書きはドキュメントの専用フォルダーに置く() {
        let dir = drafts_dir().unwrap();
        assert!(dir.is_absolute());
        assert!(dir.ends_with("申請ブリッジ/下書き"), "{}", dir.display());
    }

    #[test]
    fn 同意は次の起動にも引き継ぐ() {
        let dir = std::env::temp_dir().join(format!("touki-settings-{}", std::process::id()));
        let mut consent = Consent::load(Some(dir.clone()));
        assert!(!consent.given());
        consent.give().unwrap();
        assert!(consent.given());
        assert!(Consent::load(Some(dir.clone())).given());
        std::fs::write(dir.join("settings.json"), "壊れた設定").unwrap();
        assert!(!Consent::load(Some(dir.clone())).given());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn 保存できなくても今回だけは同意済みにする() {
        let file = std::env::temp_dir().join(format!("touki-consent-{}", std::process::id()));
        std::fs::write(&file, "").unwrap();
        for (dir, saved) in [(None, true), (Some(file.join("設定")), false)] {
            let mut consent = Consent::load(dir.clone());
            assert_eq!(consent.give().is_ok(), saved);
            assert!(consent.given());
            assert!(!Consent::load(dir).given());
        }
        std::fs::remove_file(&file).unwrap();
    }
}
