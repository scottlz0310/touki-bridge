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

/// 入力内容が Claude へ送られることに同意済みか。
pub fn consented(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("settings.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .is_some_and(|v| v["consented"] == true)
}

pub fn save_consent(dir: &Path) -> Result<()> {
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
    fn 同意は保存するまで無い扱い() {
        let dir = std::env::temp_dir().join(format!("touki-settings-{}", std::process::id()));
        assert!(!consented(&dir));
        save_consent(&dir).unwrap();
        assert!(consented(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
