//! 本物の Claude Code との会話の確認。利用枠を使うため、普段の試験では動かさない。

use std::path::PathBuf;
use std::time::Duration;

use touki_bridge::chat::{Event, Launch, Session, find_claude};

/// `TOUKI_TALK` の各行を順に話しかけ、応答を表示する。
#[test]
#[ignore = "Claude の利用枠を使う"]
fn 会話できる() {
    let dir = PathBuf::from(std::env::var("TOUKI_TALK_DIR").unwrap());
    let talk = std::env::var("TOUKI_TALK").unwrap();
    let claude = find_claude().unwrap();
    let mut session = Session::start(
        &Launch {
            claude: &claude,
            bridge: env!("CARGO_BIN_EXE_touki-bridge").as_ref(),
            drafts: Some(&dir.join("drafts")),
            work_dir: &dir,
        },
        || {},
    )
    .unwrap();
    for line in talk.lines() {
        println!("＞ {line}");
        session.send(line).unwrap();
        loop {
            match session
                .events
                .recv_timeout(Duration::from_secs(150))
                .unwrap()
            {
                Event::TurnDone => break,
                Event::Failed(reason) => panic!("{reason}"),
                event => println!("{event:?}"),
            }
        }
    }
}
