//! 標準入出力で動く MCP サーバー（1 行 1 メッセージの JSON-RPC）。

use std::io::{BufRead, Write};

use serde_json::{Value, json};

use crate::error::{IoContext, Result};
use crate::tools::{Bridge, definitions};

const LATEST_PROTOCOL: &str = "2025-06-18";
const PROTOCOLS: [&str; 3] = [LATEST_PROTOCOL, "2025-03-26", "2024-11-05"];

pub const INSTRUCTIONS: &str = "申請用総合ソフト（法務省）で使う申請書の下書きを作るための機能です。\
流れ: search_procedures で様式を探す → get_form で欄を確認 → 足りない事項を本人に尋ねる → \
check_draft で点検 → 本人の同意を得て create_draft → 取り込み手順を案内。\
申請・送信・署名・納付はできません。事実を推測で補わず、必ず本人に確かめてください。";

/// 橋渡しの準備に失敗しても接続は保ち、機能を呼ばれたときに理由を返す。
pub fn serve(bridge: Result<Bridge>, input: impl BufRead, mut output: impl Write) -> Result<()> {
    for line in input.lines() {
        let line = line.context("入力を読めません")?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(message) => handle(&bridge, &message),
            Err(e) => Some(failure(
                &Value::Null,
                -32700,
                &format!("JSON を読めません: {e}"),
            )),
        };
        if let Some(reply) = reply {
            writeln!(output, "{reply}").context("応答を書けません")?;
            output.flush().context("応答を書けません")?;
        }
    }
    Ok(())
}

fn handle(bridge: &Result<Bridge>, message: &Value) -> Option<Value> {
    let id = message.get("id")?;
    let method = message.get("method").and_then(Value::as_str)?;
    let params = &message["params"];
    let result = match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let version = PROTOCOLS
                .into_iter()
                .find(|v| *v == asked)
                .unwrap_or(LATEST_PROTOCOL);
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "touki-bridge", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": definitions()}),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            let (text, is_error) = match bridge {
                Ok(bridge) => match bridge.call(name, &params["arguments"]) {
                    Ok(text) => (text, false),
                    Err(error) => (error.to_string(), true),
                },
                Err(error) => (error.to_string(), true),
            };
            json!({"content": [{"type": "text", "text": text}], "isError": is_error})
        }
        _ => {
            return Some(failure(
                id,
                -32601,
                &format!("{method} には対応していません"),
            ));
        }
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn failure(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;

    fn talk(input: &str) -> Vec<Value> {
        let mut out = Vec::new();
        serve(Err(Error::msg("未準備")), input.as_bytes(), &mut out).unwrap();
        String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    #[test]
    fn 手順どおりに応答する() {
        let replies = talk(concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":"a","method":"tools/list"}"#,
            "\nこわれた行\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"how_to_import"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#,
        ));
        assert_eq!(replies.len(), 5);
        assert_eq!(replies[0]["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(replies[1]["id"], "a");
        assert_eq!(replies[1]["result"]["tools"].as_array().unwrap().len(), 9);
        assert_eq!(replies[2]["error"]["code"], -32700);
        assert_eq!(replies[3]["result"]["isError"], true);
        assert_eq!(replies[4]["error"]["code"], -32601);
    }
}
