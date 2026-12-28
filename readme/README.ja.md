<p align="center">
  <img src="../packaging/windows/txtlens-icon-1024.png" width="128" alt="TxtLens アイコン">
</p>

<h1 align="center">TxtLens</h1>

<p align="center"><b>メモ帳のようにシンプル。それでいて巨大なファイルも一瞬で開き、検索も編集もできる。</b></p>

<p align="center">
  <a href="../README.md">English</a> |
  <a href="./README.zh-CN.md">简体中文</a> |
  <a href="./README.zh-TW.md">繁體中文</a> |
  <b>日本語</b> |
  <a href="./README.ko.md">한국어</a> |
  <a href="./README.es.md">Español</a> |
  <a href="./README.fr.md">Français</a> |
  <a href="./README.de.md">Deutsch</a> |
  <a href="./README.pt.md">Português</a> |
  <a href="./README.ru.md">Русский</a>
</p>

<p align="center">
  <a href="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml"><img src="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT License"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey.svg" alt="プラットフォーム: Windows | macOS | Linux">
  <img src="https://img.shields.io/badge/Rust-stable-orange.svg" alt="Rust stable">
</p>

## ダウンロード

| プラットフォーム | ダウンロード |
|---|---|
| **Windows**（インストーラー、ユーザー単位、管理者権限不要） | **[TxtLens-Setup-0.5.5.exe](https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.5.5.exe)** |
| 全プラットフォーム / 他のバージョン | [GitHub Releases](https://github.com/w0520yb-cyber/txtlens/releases) |

> Windows インストーラーはまだコード署名されていないため、初回実行時に
> SmartScreen の警告が出る場合があります。**詳細情報 → 実行**を選んで
> ください。macOS 版はまだ公証されていないため、初回は右クリックして
> **開く**を選んでください。

## なぜ TxtLens なのか

Windows のメモ帳は、数百 MB のログを開くと固まってしまいます。分割表示
のビューアーは開けても、ファイルが細切れになって読みにくく、1 つの文書
として編集できません。高機能エディターはファイル全体をメモリに読み込み、
動作が重くなります。

TxtLens は分割を内部に隠します。ファイルは読み込まずにメモリマップし、
画面に見える行だけを描画し、編集はピーステーブルで行います。2 KB でも
2 GB でも、開くのは 1 つの連続した編集可能な文書です。

## 機能

- **巨大ファイルが一瞬で開く** — `mmap` + 疎な行インデックス（1024 行
  ごとにチェックポイント 1 つ）。「開き方」のダイアログも読み取り専用
  ロックもありません。
- **仮想スクロール** — 見える行だけをレイアウト・描画するので、100 万行
  のログも滑らかにスクロールできます。
- **本格的に編集可能** — ピーステーブル編集、元に戻す/やり直し、選択と
  クリップボード、CJK IME の変換、アトミックな保存（一時ファイル +
  リネーム。Windows では先にマッピングを解除）。
- **文字コードに強い** — UTF-8、UTF-16LE/BE、GB18030（GBK を含む）を
  自動判別し、変換せず元の文字コードのまま保存します。他のエディターで
  名前を付けて保存では UTF-8、GB18030、UTF-16LE へ変換もできます。
  他のエディターで文字化けする中国語テキストのために作られました。
- **高速検索** — `Ctrl+F` ポップアップ、進捗表示とキャンセル付きの
  バックグラウンド・バイト単位検索、ヒットのハイライトと k/N ジャンプ。
- **マルチタブ** — ファイルを開くと現在のタブを置き換えずに新しいタブが
  開きます。同一ファイルの重複排除、未保存ドット、閉じる際の確認、
  `Ctrl+W` / `Ctrl+Tab` / `Ctrl+1..9`、名前を付けて保存できる新規タブ。
- **シンタックスハイライト** — SQL、JSON、XML、YAML、Rust、Python の
  6 言語でキーワード/文字列/数値/コメントを色分け（見える行だけ走査）。
- **Markdown 編集/分割/プレビュー** — `.md` ファイルは自動でレンダリング
  表示になり、タブバー右上から編集・分割（ライブプレビュー、スクロール
  同期）・プレビューの 3 モードを切り替えられます（`Ctrl+Shift+V` で循環）。
  見出し、リスト、引用、コードブロック、表、リンクに対応。巨大なファイルは
  編集モードのままです。
- **Apple 風のすっきりした UI** — 細い区切り線、カプセル型タブ、カード型
  ダイアログ、システムに追従するダークモード、「開く / 新規」の入口が
  ある空状態ページ。デモデータも余計なものもありません。
- **Windows 連携** — 25 種類のテキスト拡張子の「プログラムから開く」に
  登録され、既定のアプリは奪いません。アプリ内の更新チェックはバージョン
  とリリースノートを表示し、インストーラーをダウンロードします
  （勝手にインストールはしません）。
- **クロスプラットフォーム** — 1 つの Rust コードベース：Windows は GPUI
  正式版、macOS は GPUI 実験版、Linux は現在 egui 版です。

意図的な非目標：プラグイン、プロジェクトツリー、
設定センター、クラウド同期。シンプルさこそが目的です。

## パフォーマンス

同梱のベンチマークスクリプトで実測（release ビルド、ウォームキャッシュ、
Linux VM、2026-12-24。方法と全表は
[docs/BENCHMARKS.md](../docs/BENCHMARKS.md)）：

| サンプル | 操作 | 中央値 |
|---|---|---:|
| 200 MiB UTF-8 ログ、1,969,942 行 | 開く + 行インデックス構築（`info`） | **89.7 ms** |
| 200 MiB UTF-8 ログ | `ERROR` の全文検索 | **77.3 ms** |

自分で再現できます：

```bash
python3 scripts/gen_big_log.py --size-mb 200 --out samples/big.log
python3 scripts/bench.py samples/big.log
```

`gen_big_log.py` は再現可能なログサンプル（UTF-8/GBK、ERROR 行、中国語行、
超長行）をストリーム生成し、`bench.py` は CLI の `info` と `search` を
計測します。

## スクリーンショット

![TxtLens — huge log with find popup](../docs/assets/screenshot-log.png)

![TxtLens — Markdown preview](../docs/assets/screenshot-markdown.png)

![TxtLens — empty state](../docs/assets/screenshot-empty.png)

## キーボードショートカット

| ショートカット | 動作 |
|---|---|
| `Ctrl+O` | ファイルを開く |
| `Ctrl+N` | 新しいタブ |
| `Ctrl+S` | 保存 |
| `Ctrl+W` | タブを閉じる |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | 次 / 前のタブ |
| `Ctrl+1..9` | タブへジャンプ |
| `Ctrl+F` | 検索（Enter = 次、Shift+Enter = 前、Esc = 閉じる） |
| `Ctrl+Z` / `Ctrl+Y` | 元に戻す / やり直し |
| `Ctrl+A` / `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | すべて選択 / コピー / 切り取り / 貼り付け |
| `Ctrl+Shift+V` | Markdown プレビューの切り替え |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | 拡大 / 縮小 / リセット |

macOS では `Ctrl` の代わりに `Cmd` を使います。

## ソースからビルド

Rust stable が必要です：

```bash
cargo build --release -p txtlens-app
cargo test --workspace
```

Linux ビルドには eframe/winit のシステムライブラリと OpenSSL（更新
チェックにシステムのネイティブ TLS を使用）が必要です。
[docs/PACKAGING.md](../docs/PACKAGING.md) を参照してください。Windows
インストーラーは Inno Setup 6 で `packaging/windows/txtlens.iss` から
ビルドします。

## アーキテクチャ

```
crates/
  txtlens-core/   # mmap ドキュメント、文字コード判別、疎な行インデックス、
                  # ピーステーブル編集、バイト単位検索 — プラットフォームコードなし
  txtlens-app/    # egui/eframe GUI: 仮想スクロール、タブ、検索ポップアップ、
                  # Markdown プレビュー、更新チェック
```

コア crate は大きなファイルを `String`/`Vec` に全量読み込むことは決して
ありません。位置はすべて元の文字コードにおけるバイトオフセットです。
プラットフォーム差異（フォント、ダイアログ、パッケージング、ファイル
関連付け、Ctrl/Cmd の対応）は薄いアプリ層にあります。

## ロードマップ

- [ ] 描画を GPUI（ネイティブ DirectWrite/CoreText テキスト）へ移行して
      フォントをよりシャープに — プロトタイプ検証済み
- [ ] 空状態ページに最近使ったファイル
- [ ] 設定の永続化（テーマ、フォントサイズ、行番号）
- [ ] 数百万文字の単一行の分割描画
- [ ] Windows インストーラーの署名 / macOS の公証

## コントリビュート

Issue と Pull Request を歓迎します。範囲は絞ってください — TxtLens は
メモ帳であって IDE ではありません。提出前に `cargo test --workspace`、
`cargo clippy --workspace -- -D warnings`、`cargo fmt --all` を実行して
ください。ベンチマークの数値にはマシン、サンプル、キャッシュ状態を
添えてください（[docs/BENCHMARKS.md](../docs/BENCHMARKS.md) 参照）。

## ライセンス

[MIT](../LICENSE) © TxtLens Contributors
