# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.3] - 2026-12-31

### Changed

- README に、用意するもの、相談から取り込みまでの手順、ほかの AI からの使い方、困ったときの対処を追加。
- リリース準備のワークフローで、GitHub の自動トークンの権限をなくした。

## [0.1.2] - 2026-12-30

### Fixed

- 「申請用総合ソフトを開く」を押すと、申請用総合ソフトではなくドキュメントフォルダーが開く不具合を修正。

## [0.1.1] - 2026-12-30

### Fixed

- 納付用の氏名フリガナに、ひらがなの「ゎ」「ゕ」「ゖ」を入れても「ワ」「カ」「ケ」にそろうように修正。
- 物件の管轄登記所コードに空文字を書くと下書きを作れない不具合を修正。書かないときと同じく、提出先の登記所で補う。
- 「ほかの AI とつなぐ」で、このアプリの場所を取得できないときに登録の内容が理由なく空になっていたのを、理由を表示するように修正。
- Claude Code が異常終了したとき、理由の行が逆順に表示される不具合を修正。

## [0.1.0] - 2026-12-29

### Added

- 申請書の下書き ZIP を作成する Windows アプリと MCP サーバー。
- Rust の品質検査、共有 lint、Codecov、Renovate、リリース用ワークフロー。

### Fixed

- 下書き一覧を、申請番号が空で作成中の案件が 1 件だけ入った ZIP に限定。
- 同じ物件の削除指定が重なっても別の物件を削除せず、単一欄の複製を拒否するように修正。
- 相対パスで指定した下書きの保存先を、画面と相談用の MCP サーバーで統一。

[Unreleased]: https://github.com/scottlz0310/touki-bridge/compare/v0.1.3...HEAD
[0.1.3]: https://github.com/scottlz0310/touki-bridge/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/scottlz0310/touki-bridge/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/scottlz0310/touki-bridge/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/scottlz0310/touki-bridge/releases/tag/v0.1.0
