// 普段は黒い画面を出さない。--mcp の標準入出力は親から渡されるので影響しない。
#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::process::ExitCode;

use touki_bridge::error::{Error, IoContext, Result};
use touki_bridge::install::Install;
use touki_bridge::mcp;
use touki_bridge::settings::drafts_dir;
use touki_bridge::tools::Bridge;
use touki_bridge::ui::{self, Options, Tab};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = parse(&args).and_then(|(mode, options)| match mode {
        Mode::Window => ui::run(options),
        Mode::Mcp => serve_mcp(options.drafts),
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

enum Mode {
    Window,
    Mcp,
}

fn serve_mcp(drafts: Option<PathBuf>) -> Result<()> {
    let bridge = drafts
        .map_or_else(drafts_dir, Ok)
        .and_then(|dir| Bridge::new(Install::find()?, dir));
    mcp::serve(bridge, std::io::stdin().lock(), std::io::stdout().lock())
}

/// `--mcp`: 画面を出さず、AI からの呼び出しに応える。
/// `--screenshot <保存先.png>`: 画面を撮って終了する。
/// `--tab consult|search|connect`: 最初に開く画面。
/// `--drafts <フォルダー>`: 下書きの保存先を変える。
fn parse(args: &[String]) -> Result<(Mode, Options)> {
    let mut mode = Mode::Window;
    let mut options = Options::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = || {
            rest.next()
                .ok_or_else(|| Error::msg(format!("{arg} の後に値を指定してください")))
        };
        match arg.as_str() {
            "--screenshot" => options.screenshot = Some(PathBuf::from(value()?)),
            "--mcp" => mode = Mode::Mcp,
            "--drafts" => {
                options.drafts = Some(
                    std::path::absolute(value()?)
                        .context("下書きの保存先を絶対パスにできません")?,
                )
            }
            "--tab" => {
                let name = value()?;
                options.tab = Tab::from_name(name)
                    .ok_or_else(|| Error::msg(format!("{name} という画面はありません")))?;
            }
            _ => return Err(Error::msg(format!("{arg} という指定はありません"))),
        }
    }
    Ok((mode, options))
}

#[test]
fn 保存先を起動場所で確定して相談用の別プロセスにも渡す() {
    let relative = "未作成の保存先/下書き";
    let expected = std::env::current_dir().unwrap().join(relative);
    let (_, options) = parse(&["--drafts".into(), relative.into()]).unwrap();
    assert_eq!(options.drafts.as_ref(), Some(&expected));
    let config =
        touki_bridge::registration::mcp_config("bridge.exe".as_ref(), options.drafts.as_deref());
    let args = config["mcpServers"]["shinsei"]["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    let (mode, child) = parse(&args).unwrap();
    assert!(matches!(mode, Mode::Mcp));
    assert_eq!(std::env::temp_dir().join(child.drafts.unwrap()), expected);
}
