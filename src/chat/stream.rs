//! Claude Code の出力を、画面で扱う出来事に変える。

use std::io::{BufRead, BufReader, Read};
use std::sync::mpsc::Sender;

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Text(String),
    /// 機能を使い始めた。中身は画面に出す説明。
    Working(&'static str),
    TurnDone,
    Failed(String),
}

/// 出力が終わるまで出来事を送り、最後に終了したことを知らせる。
/// `errors` も同時に読む。溜めたままにすると相手が書き込めずに止まるため。
pub(super) fn relay(
    output: impl Read,
    errors: impl Read + Send + 'static,
    sender: &Sender<Event>,
    wake: &impl Fn(),
) {
    let details = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = BufReader::new(errors).read_to_string(&mut text);
        text
    });
    pump(BufReader::new(output), sender, wake);
    let details = details.join().unwrap_or_default();
    let lines: Vec<_> = details.lines().collect();
    let tail = lines[lines.len().saturating_sub(3)..].join(" ");
    let _ = sender.send(Event::Failed(
        format!("Claude Code が終了しました。{tail}")
            .trim()
            .to_owned(),
    ));
    wake();
}

fn pump(output: impl BufRead, sender: &Sender<Event>, wake: &impl Fn()) {
    for line in output.lines().map_while(std::io::Result::ok) {
        for event in parse_line(&line) {
            if sender.send(event).is_err() {
                return;
            }
        }
        wake();
    }
}

fn parse_line(line: &str) -> Vec<Event> {
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    match message["type"].as_str() {
        Some("system") if message["subtype"] == "init" => {
            let connected = message["mcp_servers"]
                .as_array()
                .is_none_or(|servers| servers.iter().all(|s| s["status"] != "failed"));
            if connected {
                Vec::new()
            } else {
                vec![Event::Failed(
                    "橋渡しの機能を起動できませんでした".to_owned(),
                )]
            }
        }
        Some("assistant") => message["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|block| match block["type"].as_str()? {
                "text" => Some(Event::Text(plain(block["text"].as_str()?))),
                "tool_use" => Some(Event::Working(working_label(block["name"].as_str()?))),
                _ => None,
            })
            .collect(),
        Some("result") if message["is_error"] == true => {
            let reason = message["result"]
                .as_str()
                .or_else(|| message["errors"][0].as_str())
                .unwrap_or("原因不明のエラーです");
            vec![Event::Failed(reason.to_owned())]
        }
        Some("result") => vec![Event::TurnDone],
        _ => Vec::new(),
    }
}

/// 装飾を使わないよう頼んでいるが、混じることがあるので強調の記号だけ外す。
fn plain(text: &str) -> String {
    text.replace("**", "").trim().to_owned()
}

fn working_label(tool: &str) -> &'static str {
    match tool.rsplit("__").next().unwrap_or_default() {
        "search_procedures" | "list_categories" => "手続を探しています",
        "get_form" => "様式の欄を調べています",
        "writing_examples" => "記載例を見ています",
        "find_office" => "登記所を探しています",
        "check_draft" => "内容を点検しています",
        "create_draft" => "下書きを作っています",
        "read_export" => "書き出しファイルを読んでいます",
        _ => "調べています",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 応答の行を出来事に変える() {
        let cases = [
            (
                r#"{"type":"assistant","message":{"content":[{"type":"text","text":"**はい**"},{"type":"tool_use","name":"mcp__shinsei__get_form"}]}}"#,
                vec![
                    Event::Text("はい".to_owned()),
                    Event::Working("様式の欄を調べています"),
                ],
            ),
            (
                r#"{"type":"result","is_error":false,"result":"x"}"#,
                vec![Event::TurnDone],
            ),
            (
                r#"{"type":"result","is_error":true,"result":"Not logged in"}"#,
                vec![Event::Failed("Not logged in".to_owned())],
            ),
            (
                r#"{"type":"system","subtype":"init","mcp_servers":[{"name":"shinsei","status":"failed"}]}"#,
                vec![Event::Failed(
                    "橋渡しの機能を起動できませんでした".to_owned(),
                )],
            ),
            (
                r#"{"type":"system","subtype":"init","mcp_servers":[{"status":"connected"}]}"#,
                vec![],
            ),
            ("こわれた行", vec![]),
        ];
        for (line, expected) in cases {
            assert_eq!(parse_line(line), expected, "{line}");
        }
    }

    #[test]
    fn 出力を順に伝え終わったら理由を添えて知らせる() {
        let output = concat!(
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"はい"}]}}"#,
            "\nこわれた行\n",
            r#"{"type":"result","is_error":false}"#,
            "\n"
        );
        for (errors, reason) in [
            ("", "Claude Code が終了しました。"),
            ("落ちました\n", "Claude Code が終了しました。落ちました"),
            (
                "one\ntwo\nthree\nfour\n",
                "Claude Code が終了しました。two three four",
            ),
        ] {
            let (sender, events) = std::sync::mpsc::channel();
            let woken = std::cell::Cell::new(0);
            relay(output.as_bytes(), errors.as_bytes(), &sender, &|| {
                woken.set(woken.get() + 1);
            });
            drop(sender);
            assert_eq!(
                events.iter().collect::<Vec<_>>(),
                [
                    Event::Text("はい".to_owned()),
                    Event::TurnDone,
                    Event::Failed(reason.to_owned()),
                ]
            );
            assert_eq!(woken.get(), 4, "3 行と終了のたびに画面を起こす");
        }
    }
}
