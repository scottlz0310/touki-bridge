//! 橋渡しの機能を AI アプリに登録するための設定と案内。

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::error::{IoContext, Result};

/// AI アプリに登録するときの名前。
pub const SERVER: &str = "shinsei";

/// 登録する、このアプリ自身の場所。
pub fn this_app() -> Result<PathBuf> {
    std::env::current_exe().context("このアプリの場所が分かりません")
}

/// `drafts` は、下書きの保存先を標準から変えるときだけ渡す。
pub fn mcp_config(exe: &Path, drafts: Option<&Path>) -> Value {
    let mut args = vec![json!("--mcp")];
    if let Some(dir) = drafts {
        args.extend([json!("--drafts"), json!(dir)]);
    }
    json!({"mcpServers": {SERVER: {"type": "stdio", "command": exe, "args": args}}})
}

/// 登録のしかた。`text` をそのまま貼り付けて使う。
pub struct Guide {
    pub app: &'static str,
    pub how: &'static str,
    pub text: String,
}

pub fn guides(exe: &Path) -> Vec<Guide> {
    let path = exe.display();
    vec![
        Guide {
            app: "Claude Code",
            how: "ターミナルに貼り付けて実行します。",
            text: format!("claude mcp add --scope user {SERVER} -- \"{path}\" --mcp"),
        },
        Guide {
            app: "Codex",
            how: "ターミナルに貼り付けて実行します。",
            text: format!("codex mcp add {SERVER} -- \"{path}\" --mcp"),
        },
        Guide {
            app: "そのほかの MCP 対応アプリ",
            how: "アプリの MCP の設定に貼り付けます。",
            text: format!("{:#}", mcp_config(exe, None)),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn どの案内も同じ名前と場所で登録する() {
        let exe = Path::new(r"C:\Program Files\申請 ブリッジ\touki-bridge.exe");
        let [claude, codex, other] = guides(exe).try_into().ok().unwrap();
        for (guide, command) in [
            (claude, "claude mcp add --scope user"),
            (codex, "codex mcp add"),
        ] {
            assert_eq!(
                guide.text,
                format!("{command} shinsei -- \"{}\" --mcp", exe.display())
            );
        }
        let config: Value = serde_json::from_str(&other.text).unwrap();
        assert_eq!(
            config,
            json!({"mcpServers": {"shinsei": {
                "type": "stdio", "command": exe, "args": ["--mcp"]
            }}})
        );
    }
}
