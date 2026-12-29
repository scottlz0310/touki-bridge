//! この PC の Claude Code を裏で動かし、橋渡しの機能だけを使わせて会話する。

mod launch;
mod stream;

use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, ChildStdin};
use std::sync::mpsc::{Receiver, channel};

use serde_json::json;

pub use launch::Launch;
pub use stream::Event;

use crate::error::{Error, IoContext, Result};
use crate::registration::mcp_config;

pub struct Session {
    child: Child,
    stdin: ChildStdin,
    pub events: Receiver<Event>,
}

pub fn find_claude() -> Option<PathBuf> {
    let standard = dirs::home_dir().map(|h| h.join(".local/bin/claude.exe"));
    let on_path = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|dir| dir.join("claude.exe"));
    standard.into_iter().chain(on_path).find(|p| p.is_file())
}

impl Session {
    /// `wake` は、新しい出来事が届くたびに呼ばれる。
    pub fn start(launch: &Launch, wake: impl Fn() + Send + 'static) -> Result<Self> {
        std::fs::create_dir_all(launch.work_dir).context("作業用フォルダーを作れません")?;
        let config = launch.work_dir.join("mcp.json");
        std::fs::write(
            &config,
            mcp_config(launch.bridge, launch.drafts).to_string(),
        )
        .context("接続の設定を書けません")?;
        let mut child = launch
            .command(&config)
            .spawn()
            .context("Claude Code を起動できません")?;
        let missing = || Error::msg("Claude Code と通信できません");
        let stdin = child.stdin.take().ok_or_else(missing)?;
        let stdout = child.stdout.take().ok_or_else(missing)?;
        let stderr = child.stderr.take().ok_or_else(missing)?;
        let (sender, events) = channel();
        std::thread::spawn(move || stream::relay(stdout, stderr, &sender, &wake));
        Ok(Self {
            child,
            stdin,
            events,
        })
    }

    pub fn send(&mut self, text: &str) -> Result<()> {
        let message = json!({
            "type": "user",
            "message": {"role": "user", "content": [{"type": "text", "text": text}]}
        });
        writeln!(self.stdin, "{message}")
            .and_then(|()| self.stdin.flush())
            .context("Claude Code へ送れません")
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // 自分が起動した子プロセスだけを止める。既に終わっていれば失敗するが問題ない。
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
