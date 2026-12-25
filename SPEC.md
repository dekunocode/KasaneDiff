# KasaneDiff v0.1.0 SPEC（図面・基板・画像・PDF ビジュアル差分ビューア）

## 1. 目的・対象ユーザー
- 機械図面・回路図・基板ガーバー画像・仕様書 PDF（A 版 vs B 版）の改訂箇所を、**完全オフライン・単一実行ファイル・爆速レスポンス** で一瞬で見抜ける Windows 向けビジュアル差分ビューア **KasaneDiff**（MIT / `deku`）。
- 公開配布（GitHub / ブログ `/apps/kasanediff/` / 単一 exe / 自己更新対応）を前提とした品質で構築する。

## 2. MVP スコープ（やること）
1. **対応入力フォーマット（画像＋PDF 両対応）**:
   - **画像**：PNG / JPEG / WebP / BMP / TIFF（`image` クレート）
   - **PDF**：PageForge（`Program/PdfSyokunin-rs`）実績の `pdfium-render` 埋め込みによる高精細ラスタライズ（DPI 選択可：150 / 200 / 300 DPI 目安）
   - **入力方法**：A / B スロットへのドラッグ＆ドロップ（2 ファイル同時ドロップで自動 A/B 割当）、`rfd::AsyncFileDialog`、CLI 引数（`kasanediff.exe a.pdf b.pdf`）、A⇔B ワンクリック入替。
   - **PDF 複数ページ同期送り**：A/B のページ番号を連動送りしつつ、A/B 個別のページオフセット補正にも対応。
2. **5 つのビジュアル比較モード（すべて同期ズーム＆パン・フィット/100% 表示対応）**:
   - **赤青（シアン／レッド）オーバーレイ**：一致部はニュートラルグレー、A のみ＝シアン、B のみ＝レッドで差分だけ鮮やかに浮き上がる（図面・基板比較の王道）。
   - **スワイプ（Split スライダー）**：ドラッグ境界線で A/B を滑らかに比較。
   - **並べて比較（Side-by-Side）**：左右並列＋同期ズーム＆パン＋同期カーソルガイド。
   - **ブリンク（点滅切替）**：自動（0.5 秒間隔トグル）または `Space` キー押下で A/B を瞬時切替。
   - **差分ヒートマップ**：ピクセル差分強度をカラーマップ表示＋差分ピクセル率（%）・しきい値（感度スライダー）調整。
3. **図面・基板比較で効く「気が利く機能」**:
   - **1px 位置合わせ微調整**：矢印キー（`Shift` で 10px）で B 画像の `(dx, dy)` オフセットをリアルタイム補正＆`0` でリセット（スキャン図面や余白ズレ対応）。
   - **差分領域の自動検出＆ジャンプ**：連結成分クラスタリングで差分バウンディングボックスを自動検出し、ハイライト枠 ON/OFF・差分件数表示・`N`/`P`（次/前の差分へズーム＆パンでジャンプ）に対応。
   - **差分画像の書き出し**：現在の比較ビュー（赤青・ヒートマップ・ハイライト枠付き等）を **PNG 保存** または **クリップボードへ画像コピー（`CF_DIB`）** してチャットや報告書へ即貼付可能。
4. **UI・共通基盤**:
   - **日 / 英 UI 切替**＋**Dark / Light テーマ**。
   - **アプリ内更新チェック＆SHA-256 自己更新**：BoardDesk 実績のゼロ追加クレート WinHTTP/BCrypt `src/updater.rs`（`dekunocode/KasaneDiff`, `kasanediff.exe`, `https://inakabito.net/apps/kasanediff/`、ツールバー `↻` アイコン＋ツールチップ＋`.occlude()` モーダル＋起動時 `.old` 自動掃除）。
   - カスタム幾何学アイコン（`.ico` / PNG）＋UTF-8 `resources/app.rc`（`ProductName=KasaneDiff`, `CompanyName=deku`, `OriginalFilename=kasanediff.exe`, `0.1.0.0`）。

## 3. Non-Goals（今回やらないこと）
- テキスト文字列ベース（OCR/抽出テキスト）の Diff、DXF/Gerber ネイティブパーサ、3 枚以上の同時比較、クラウド連携。
- リモート GitHub リポジトリ作成・`git push`・ブログ記事作成（ローカル実機確認後に実施）。

## 4. UI / UX・品質方針
- `gpui-windows-dev` 厳守（`rfd::AsyncFileDialog`、モーダル `.occlude()`、BGRA `RenderImage`、`0xc0000409` RefCell 再入防止）。
- 図面・基板が主役になるミニマルなツールバー構成（デフォルト 1240×760 / 最小 920×580 で崩れ・文字切れゼロ）。

## 5. 技術方針・制約
- Rust edition 2024 / `gpui 0.3.0` / `image` / `pdfium-render`（PageForge の埋め込みランタイム方式を流用）/ `rfd` / `windows 0.62` / `serde` + `serde_json` の最小構成。
- 配置先：`C:\Users\makab\OneDrive\ドキュメント\Program\KasaneDiff`（参考資産：`Program/Oripix/native/oripix-app/src/ui/compare_view.rs`, `Program/PdfSyokunin-rs/src/pdf/runtime.rs`, `Program/BoardDesk/src/updater.rs`）。

## 6. 完了条件（Acceptance Criteria）
1. `cargo test`（赤青合成・ヒートマップ・差分率・連結成分クラスタリング＆ジャンプ・オフセット補正・PDF ページ同期・設定・updater テスト全通過）と `cargo clippy --all-targets -- -D warnings` がグリーン。
2. `cargo build --release` で単一 `kasanediff.exe` が生成され、`verify-version-info.ps1` で `VERSION_INFO_OK`（`KasaneDiff` / `deku` / `0.1.0.0`, UTF-8 clean）を確認。
3. `ponytail-review`（0 Must-Fix）および `windows-app-qa`（隔離 APPDATA 環境で実機起動、テスト用 2 枚の画像＆複数ページ PDF での 5 モード切替・1px オフセット・差分枠ジャンプ・PNG 保存＆クリップボードコピー・日/英＆Dark/Light・`#32770` 3.5 秒保持、スクショ目視＋`ui-qa` 0 欠陥、Event ID 1000=0、残留プロセス 0）を完走。
4. `git init -b main` でローカルコミットまで完了（`git push` 禁止）。
