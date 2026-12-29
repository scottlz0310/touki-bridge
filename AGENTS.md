# 申請ブリッジの開発

- Windows の開発環境とフックの準備は [README](README.md#開発) に従う。整形は `mise exec -- lefthook run format-fix` と `cargo fmt` を使う。
- `src/main.rs`、`ui`、`mcp` は入出力に集中させる。様式の解釈は `form`、入力規則は `rules`、下書き生成は `draft` と `archive` に集約する。
- 申請用総合ソフトの探索、COM、Claude Code との通信はそれぞれ `install`、`msxml`、`chat` に隔離する。元のソフトや保存済み申請には書き込まない。
- 取り込み仕様の変更前に [調査記録](MECHANICS.md) と実環境を照合する。本人の申請データ、会話ログ、画面キャプチャはコミットしない。
