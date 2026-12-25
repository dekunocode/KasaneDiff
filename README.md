# KasaneDiff

日本語 | [English](README.en.md) | [简体中文](README.zh-CN.md)

**Rust + GPUI** で構築された、Windows 向けの超軽量・完全オフライン ビジュアル差分ビューアです。

機械図面・回路図・基板レイアウト・画像・複数ページ PDF（A 版 vs B 版）の改訂箇所を、インストール不要の単一実行ファイルで瞬時に見抜くことに特化しています。

![KasaneDiff Dark Theme — Red/Blue Overlay & Diff Boxes](docs/images/kasanediff-overlay-dark.png)

<details>
<summary>ライトテーマ・スワイプ比較（Light Theme / Swipe Mode）のスクリーンショット</summary>

![KasaneDiff Light Theme — Swipe Comparison](docs/images/kasanediff-split-light.png)

</details>

---

## 主な機能

### 1. 5 つのビジュアル比較モード（同期ズーム＆パン対応）
すべてのモードでマウスホイールズーム・ドラッグパン・全体フィット（`F` / `Ctrl+0`）・100% 表示（`Ctrl+1`）が完全に同期します。
- **赤青オーバーレイ（`1`）**: 一致部はニュートラルグレー、A のみ＝シアン、B のみ＝レッドで描画し、図面や基板の改訂箇所だけを鮮やかに浮かび上がらせます。
- **スワイプ（`2`）**: ドラッグ可能な垂直スライダー境界線で A / B を滑らかに比較できます。
- **並べて比較（`3`）**: A / B を左右並列表示し、ズーム・パンおよびクロスヘア（カーソルガイド）を連動させます。
- **ブリンク（`4`）**: 0.5 秒間隔の自動点滅トグル、または `Space` キーによる瞬時切替で微細な変化を視認できます。
- **差分ヒートマップ（`5`）**: ピクセル差分強度をカラーマップで可視化し、差分ピクセル率（`Δ %`）と感度しきい値（1〜100）をリアルタイム調整できます。

### 2. 画像＋複数ページ PDF 同期比較（PDFium 内蔵）
- **対応フォーマット**: PNG / JPEG / WebP / BMP / TIFF および PDF（PDFium ランタイムを実行ファイルへ内蔵、150 / 200 / 300 DPI 切替対応）。
- **直感的な読込**: 2 ファイル同時ドラッグ＆ドロップによる A / B 自動割当、ファイルダイアログ、CLI 引数起動、A ⇔ B ワンクリック入替（`S`）に対応しています。
- **PDF 同期ページ送り**: `PageUp` / `PageDown` で A / B を連動送りしつつ、A / B 個別のページオフセット補正にも対応します。

### 3. 1px 位置合わせ微調整 & 差分領域の自動検出・ジャンプ
- **1px B-オフセット補正**: 矢印キー（1px）/ `Shift + 矢印キー`（10px）で B 画像の位置ズレをリアルタイム補正し、`0` キーで `(0, 0)` にリセットできます（スキャン図面や余白ズレに有効）。
- **差分枠の自動検出＆ジャンプ**: 連結成分クラスタリングにより差分領域のバウンディングボックスを自動検出し、差分件数バッジ表示・ハイライト枠 ON/OFF（`B`）・`N` / `P` キーによる次/前の差分箇所へのズーム＆パンジャンプに対応しています。

### 4. 差分ビューの PNG 保存 & クリップボードコピー（`CF_DIB`）
- 現在の比較ビュー（赤青オーバーレイ・ヒートマップ・ハイライト枠付き等）を **`Ctrl+S`** で PNG ファイルとして保存、または **`Ctrl+C`** で Windows クリップボード（`CF_DIB`）へ直接コピーし、チャットや報告書へそのまま貼り付けられます。

### 5. 日 / 英 UI・Dark / Light テーマ・SHA-256 アプリ内自己更新
- ツールバーから **日本語 / 英語 UI** および **Dark / Light テーマ** を即座に切り替えられます（設定とウィンドウ位置は `%APPDATA%\KasaneDiff\settings.json` へ自動保存）。
- ツールバーの更新ボタン（`↻`）および起動時チェックから GitHub Releases の最新版を確認でき、**SHA-256 検証付きのアプリ内自己更新**（起動時の `.old` 自動掃除対応）を行えます。

---

## 動作環境

- **OS**: Windows 10 / 11 (x64)
- **外部ランタイム**: 不要（PDFium ランタイム内蔵の単一実行ファイル）
- **ビルド環境**: Rust ツールチェーン（Edition 2024 対応・MSVC ターゲット `x86_64-pc-windows-msvc`）および Windows SDK（リソースコンパイラ `rc.exe`）

---

## ダウンロード（Windows x64）

[Releases](https://github.com/dekunocode/KasaneDiff/releases) から `kasanediff.exe` をダウンロードして、そのまま起動できます（インストール不要の単一実行ファイル）。各リリースには検証用の `SHA256SUMS.txt` も同梱しています。

---

## キーボードショートカット

| キー | 動作 |
| --- | --- |
| `1` / `2` / `3` / `4` / `5` | 比較モード切替（赤青 / スワイプ / 並べて / ブリンク / ヒートマップ） |
| 矢印キー / `Shift + 矢印キー` | B 画像の位置オフセット微調整（1px / 10px） |
| `0` | 位置オフセットを `(0, 0)` にリセット |
| `B` | 差分ハイライト枠の表示 ON/OFF |
| `N` / `P` | 次 / 前の差分領域へズーム＆パンでジャンプ |
| `Space` | ブリンク切替（A / B 瞬時トグル） |
| `PageUp` / `PageDown` | PDF 同期ページ送り（前 / 次のページ） |
| `F` / `Ctrl+0` | 全体フィット表示 |
| `Ctrl+1` | 100% 等倍表示 |
| `+` / `-` | ズームイン / ズームアウト |
| `S` | A と B を入替 |
| `Ctrl+S` | 現在の差分ビューを PNG 保存 |
| `Ctrl+C` | 現在の差分ビューをクリップボードへコピー（`CF_DIB`） |
| `Esc` | モーダルを閉じる |

---

## ビルド・テスト・実行

```powershell
# ユニットテストの実行
cargo test

# 静的解析（警告ゼロチェック）
cargo clippy --all-targets -- -D warnings

# リリースビルド（アイコン・バージョン情報・PDFium ランタイム埋め込み済み）
cargo build --release

# 実行（CLI 引数で比較元 A / 比較先 B を直接指定可能）
.\target\release\kasanediff.exe [file_a] [file_b]
```

---

## プロジェクト構成

```text
├── .github/workflows/    # Windows x64 リリース自動ビルドワークフロー
├── docs/images/          # README 用スクリーンショット (Overlay Dark / Swipe Light)
├── native/               # 埋め込み用 PDFium ランタイム (pdfium.dll)
├── resources/            # Win32 アプリケーションアイコン・バージョン情報 (.rc / .ico / .png)
└── src/
    ├── main.rs           # アプリ起動・CLI 引数・ウィンドウ状態復元/保存
    ├── settings.rs       # JSON 設定の読み書き・サニタイズ・画面境界検証
    ├── i18n.rs           # 日本語 / 英語ローカライズ定義
    ├── loader.rs         # 画像・PDF 統一ローダ
    ├── pdf_runtime.rs    # 内蔵 PDFium 展開・高精細ラスタライズ・ページ同期
    ├── diff_engine.rs    # 赤青合成・ヒートマップ・差分率・連結成分クラスタリング
    ├── updater.rs        # WinHTTP / BCrypt による SHA-256 検証付き自己更新
    ├── win32.rs          # Win32 アイコン設定・CF_DIB クリップボードコピー
    └── ui/               # GPUI ツールバー・比較キャンバス・テーマ・更新モーダル
```

---

## ライセンス

This project is licensed under the **MIT License** (Copyright (c) 2026 deku) — 詳細は [LICENSE](LICENSE) を参照してください。

※ 埋め込み PDF レンダリングに使用している PDFium バイナリは Chromium / PDFium プロジェクトのライセンス（BSD-3-Clause / Apache-2.0）の下で提供されています。
