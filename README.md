# 申請ブリッジ

法務省「申請用総合ソフト」を一切変更せずに、言葉での相談から申請書の下書きを作るデスクトップアプリです。
下書きは、申請用総合ソフトの「データの取り込み」で読める ZIP として保存します。

## 使い方

1. `cargo run --release` で起動し、「相談する」にしたい手続を書きます（Claude Code が必要です）。
2. できた下書きを、画面の右側の手順に沿って申請用総合ソフトへ取り込みます。
3. 編集画面で内容を確認し、「完了」・添付・署名・送信・納付を本人が行います。

「手続を探す」は AI なしで使えます。Codex など別の AI から使う設定は「ほかの AI とつなぐ」にあります。

## できないこと

- 申請の送信、署名、納付、ファイルの添付
- 取下書・補正の作成（申請用総合ソフトの一覧にある元の申請から作ります）
- 同時申請様式の、もう一方の書類の作成
- 税額・管轄・必要書類の判断

## データの扱い

- 申請用総合ソフトの様式と一覧を読むだけで、ソフト本体・設定・保存済みの申請には触れません。
- 下書きは `ドキュメント\申請ブリッジ\下書き`、同意の記録は `%APPDATA%\touki-bridge` に保存します。会話は保存しません。
- 相談の内容は、使う AI の提供元（標準では Anthropic）へ送られます。

## 起動時の指定

| 指定                             | 働き                                               |
| -------------------------------- | -------------------------------------------------- |
| `--mcp`                          | 画面を出さず、MCP サーバーとして標準入出力で応える |
| `--screenshot <保存先.png>`      | 画面を撮影して終了する                             |
| `--tab consult\|search\|connect` | 最初に開く画面を選ぶ                               |
| `--drafts <フォルダー>`          | 下書きの保存先を変える                             |

## 開発

Windows で Rust（rustup、MSVC の C++ ビルドツール）、mise、Docker を用意します。
Rust の版とコンポーネントは `rust-toolchain.toml`、開発ツールは `mise.toml` で管理します。
設定を確認してから次を実行してください。mise をシェルで有効化していない場合は、以下のように `mise exec --` を使います。
コミット時の共有 lint には Docker の起動が必要です。

```sh
mise trust
mise install
mise exec -- lefthook install
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked
cargo test --locked
mise exec -- cargo llvm-cov --locked --lcov --output-path target/lcov.info
```

`tests/all_forms.rs` は、インストール済みの申請用総合ソフトの全様式を使います。ソフトが無い PC では何もせず成功します。
仕組みの根拠は [MECHANICS.md](MECHANICS.md) にあります。

## リリース

GitHub Actions の Secrets にリリース用 GitHub App の `RELEASE_BOT_CLIENT_ID` と `RELEASE_BOT_PRIVATE_KEY` を登録します。
Prepare Release にバージョンを指定し、生成された PR を確認します。
マージ時にコミットの件名が `chore(release): ` で始まると、Publish Release が GitHub Release を作成します。実行ファイルの添付は行いません。

## ライセンス

[MIT License](LICENSE)
