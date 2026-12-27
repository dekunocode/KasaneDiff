use crate::settings::Language;
use crate::win32::system_locale_name;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedLang {
    Ja,
    En,
}

impl ResolvedLang {
    pub fn resolve(lang: Language) -> Self {
        match lang {
            Language::Ja => Self::Ja,
            Language::En => Self::En,
            Language::Auto => {
                let locale = system_locale_name().to_ascii_lowercase();
                if locale.starts_with("ja") {
                    Self::Ja
                } else {
                    Self::En
                }
            }
        }
    }

    pub fn is_ja(self) -> bool {
        self == Self::Ja
    }

    pub fn code_label(self) -> &'static str {
        match self {
            Self::Ja => "JP",
            Self::En => "EN",
        }
    }

    pub fn toggled_setting(self) -> Language {
        match self {
            Self::Ja => Language::En,
            Self::En => Language::Ja,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Texts {
    pub lang: ResolvedLang,
}

impl Texts {
    pub fn new(lang: Language) -> Self {
        Self {
            lang: ResolvedLang::resolve(lang),
        }
    }

    pub fn pick(self, ja: &'static str, en: &'static str) -> &'static str {
        if self.lang.is_ja() { ja } else { en }
    }

    pub fn window_title(self) -> &'static str {
        self.pick(
            "KasaneDiff — 図面・基板・画像・PDF ビジュアル差分ビューア",
            "KasaneDiff — Visual Diff Viewer for Drawings, PCBs, Images & PDFs",
        )
    }

    pub fn open_a(self) -> &'static str {
        self.pick("A を開く", "Open A")
    }

    pub fn open_b(self) -> &'static str {
        self.pick("B を開く", "Open B")
    }

    pub fn swap_tip(self) -> &'static str {
        self.pick("A と B を入替 (S)", "Swap A & B (S)")
    }

    pub fn mode_red_blue(self) -> &'static str {
        self.pick("赤青", "Red/Blue")
    }

    pub fn mode_swipe(self) -> &'static str {
        self.pick("スワイプ", "Swipe")
    }

    pub fn mode_side_by_side(self) -> &'static str {
        self.pick("並べて", "Side")
    }

    pub fn mode_blink(self) -> &'static str {
        self.pick("ブリンク", "Blink")
    }

    pub fn mode_heatmap(self) -> &'static str {
        self.pick("ヒートマップ", "Heatmap")
    }

    pub fn export_png_tip(self) -> &'static str {
        self.pick("現在の差分ビューを PNG 保存 (Ctrl+S)", "Save current diff view as PNG (Ctrl+S)")
    }

    pub fn copy_img(self) -> &'static str {
        self.pick("コピー", "Copy")
    }

    pub fn copy_img_tip(self) -> &'static str {
        self.pick("現在の差分ビューをクリップボードへコピー (Ctrl+C)", "Copy current diff view to clipboard (Ctrl+C)")
    }

    pub fn lang_tip(self) -> &'static str {
        self.pick("English に切替", "Switch to Japanese")
    }

    pub fn theme_tip_to_light(self) -> &'static str {
        self.pick("ライトテーマへ切替", "Switch to Light theme")
    }

    pub fn theme_tip_to_dark(self) -> &'static str {
        self.pick("ダークテーマへ切替", "Switch to Dark theme")
    }

    #[cfg(not(feature = "offline"))]
    pub fn update_tip(self) -> &'static str {
        self.pick("アップデート確認", "Check for updates")
    }

    #[cfg(not(feature = "offline"))]
    pub fn update_tip_available(self) -> &'static str {
        self.pick("新しいバージョンが利用可能です", "New version available")
    }

    pub fn fit(self) -> &'static str {
        self.pick("全体", "Fit")
    }

    pub fn boxes_label(self) -> &'static str {
        self.pick("枠", "Boxes")
    }

    pub fn boxes_tip(self) -> &'static str {
        self.pick("差分ハイライト枠の表示切替 (B)", "Toggle diff highlight boxes (B)")
    }

    pub fn prev_diff_tip(self) -> &'static str {
        self.pick("前の差分へジャンプ (P)", "Jump to previous diff (P)")
    }

    pub fn next_diff_tip(self) -> &'static str {
        self.pick("次の差分へジャンプ (N)", "Jump to next diff (N)")
    }

    pub fn threshold_label(self) -> &'static str {
        self.pick("感度", "Sens")
    }

    pub fn offset_reset_tip(self) -> &'static str {
        self.pick("位置補正をリセット (0)", "Reset B offset (0)")
    }

    pub fn drop_title(self) -> &'static str {
        self.pick(
            "2 つの画像または PDF を並べてビジュアル比較",
            "Compare Two Images or PDFs Visually",
        )
    }

    pub fn drop_subtitle(self) -> &'static str {
        self.pick(
            "PNG / JPEG / WebP / BMP / TIFF / PDF に対応。2 ファイルを同時ドロップで A / B 自動割当。",
            "Supports PNG / JPEG / WebP / BMP / TIFF / PDF. Drop 2 files together to auto-assign A & B.",
        )
    }

    pub fn slot_a_hint(self) -> &'static str {
        self.pick("クリックして比較元 A を選択、またはドロップ", "Click to select Base (A) or drop here")
    }

    pub fn slot_b_hint(self) -> &'static str {
        self.pick("クリックして比較先 B を選択、またはドロップ", "Click to select Revised (B) or drop here")
    }

    pub fn drop_overlay_text(self) -> &'static str {
        self.pick(
            "ここにドロップして比較（2 ファイル同時で A / B 自動割当）",
            "Drop files here to compare (2 files auto-assign A & B)",
        )
    }

    pub fn loading_text(self) -> &'static str {
        self.pick("読込・差分計算中...", "Loading & computing diff...")
    }

    pub fn status_shortcuts(self) -> &'static str {
        self.pick(
            "1-5:モード  A:自動整列  L:ルーペ(右ドラッグ可)  Ctrl+V:貼付比較  矢印:1px補正  N/P:差分ジャンプ  D:リスト  M:マップ",
            "1-5:Mode  A:Auto-Align  L:Loupe(R-Drag)  Ctrl+V:Paste  Arrows:1px  N/P:Diff Jump  D:List  M:Map",
        )
    }

    pub fn toast_copied(self) -> &'static str {
        self.pick("差分画像をクリップボードにコピーしました", "Copied diff image to clipboard")
    }

    pub fn toast_saved_prefix(self) -> &'static str {
        self.pick("PNG を保存しました: ", "Saved PNG: ")
    }

    pub fn toast_swapped(self) -> &'static str {
        self.pick("A と B を入れ替えました", "Swapped A and B")
    }

    pub fn toast_offset_reset(self) -> &'static str {
        self.pick("位置補正を (0, 0) にリセットしました", "Reset offset to (0, 0)")
    }

    pub fn toast_no_diffs(self) -> &'static str {
        self.pick("差分領域は検出されませんでした", "No diff regions detected")
    }

    pub fn dialog_open_title_a(self) -> &'static str {
        self.pick("比較元 (A) の画像または PDF を選択", "Select Base (A) Image or PDF")
    }

    pub fn dialog_open_title_b(self) -> &'static str {
        self.pick("比較先 (B) の画像または PDF を選択", "Select Revised (B) Image or PDF")
    }

    pub fn dialog_save_png_title(self) -> &'static str {
        self.pick("差分画像を PNG として保存", "Save Diff Image as PNG")
    }

    #[cfg(not(feature = "offline"))]
    pub fn update_modal_title(self) -> &'static str {
        self.pick("ソフトウェアの更新", "Software Update")
    }

    #[cfg(not(feature = "offline"))]
    pub fn update_checking(self) -> &'static str {
        self.pick("最新バージョンを確認しています...", "Checking for updates...")
    }

    #[cfg(not(feature = "offline"))]
    pub fn update_up_to_date(self) -> &'static str {
        self.pick("最新バージョンを使用中です。", "You are using the latest version.")
    }

    #[cfg(not(feature = "offline"))]
    pub fn update_available_label(self) -> &'static str {
        self.pick("新しいバージョンが利用可能です", "A new version is available")
    }

    #[cfg(not(feature = "offline"))]
    pub fn update_download_and_apply(self) -> &'static str {
        self.pick("ダウンロードして更新", "Download & Update")
    }

    #[cfg(not(feature = "offline"))]
    pub fn update_recheck(self) -> &'static str {
        self.pick("再確認", "Check Again")
    }

    #[cfg(not(feature = "offline"))]
    pub fn update_open_page(self) -> &'static str {
        self.pick("ダウンロードページを開く", "Open Download Page")
    }

    #[cfg(not(feature = "offline"))]
    pub fn update_verifying(self) -> &'static str {
        self.pick("SHA-256 署名ハッシュを検証中...", "Verifying SHA-256 checksum...")
    }

    #[cfg(not(feature = "offline"))]
    pub fn update_restart_now(self) -> &'static str {
        self.pick("再起動して適用", "Restart to Apply")
    }

    pub fn close(self) -> &'static str {
        self.pick("閉じる", "Close")
    }

    pub fn blink_auto_on(self) -> &'static str {
        self.pick("自動点滅 ON", "Auto Blink ON")
    }

    pub fn blink_auto_off(self) -> &'static str {
        self.pick("自動点滅 OFF", "Auto Blink OFF")
    }

    pub fn waiting_other_slot(self) -> &'static str {
        self.pick("もう一方のファイル（A または B）を追加すると差分が表示されます", "Load the other file (A or B) to compute visual diff")
    }

    // --- v0.2.0 UX Overhaul strings ---

    pub fn auto_align_label(self) -> &'static str {
        self.pick("自動整列", "Auto")
    }

    pub fn auto_align_busy(self) -> &'static str {
        self.pick("整列中...", "Aligning...")
    }

    pub fn auto_align_tip(self) -> &'static str {
        self.pick("A/B の位置ズレを自動検出して補正 (A)", "Auto-detect & align A/B offset (A)")
    }

    pub fn toast_auto_aligned(self, dx: i32, dy: i32, ms: u128) -> String {
        if self.lang.is_ja() {
            if dx == 0 && dy == 0 {
                format!("自動位置合わせ: ズレなし (0, 0) [{ms}ms]")
            } else {
                format!("自動位置合わせ完了: B ({dx:+}, {dy:+}) [{ms}ms]")
            }
        } else if dx == 0 && dy == 0 {
            format!("Auto-align: already aligned (0, 0) [{ms}ms]")
        } else {
            format!("Auto-aligned: B ({dx:+}, {dy:+}) [{ms}ms]")
        }
    }

    pub fn checklist_title(self) -> &'static str {
        self.pick("差分チェック", "Diff Checklist")
    }

    pub fn checklist_btn(self) -> &'static str {
        self.pick("リスト", "List")
    }

    pub fn checklist_tip(self) -> &'static str {
        self.pick("差分チェックリストを開閉 (D)", "Toggle diff checklist panel (D)")
    }

    pub fn checklist_empty(self) -> &'static str {
        self.pick("差分は検出されませんでした", "No differences detected")
    }

    pub fn checklist_checked_tip(self) -> &'static str {
        self.pick("確認済みを切替", "Toggle reviewed checkmark")
    }

    pub fn minimap_title(self) -> &'static str {
        self.pick("ミニマップ", "Minimap")
    }

    pub fn minimap_btn(self) -> &'static str {
        self.pick("マップ", "Map")
    }

    pub fn minimap_tip(self) -> &'static str {
        self.pick("全体ミニマップの表示切替 (M)", "Toggle overview minimap (M)")
    }

    pub fn loupe_label(self) -> &'static str {
        self.pick("ルーペ", "Loupe")
    }

    pub fn loupe_tip(self) -> &'static str {
        self.pick(
            "3.5x 拡大ルーペ切替 (L / 右ドラッグ長押し / Shift+L で内容切替)",
            "Toggle 3.5x Loupe (L / Right-drag hold / Shift+L to switch source)",
        )
    }

    pub fn loupe_mode_overlay(self) -> &'static str {
        self.pick("赤青", "Overlay")
    }

    pub fn loupe_mode_b(self) -> &'static str {
        self.pick("B透視", "Peek B")
    }

    pub fn loupe_mode_a(self) -> &'static str {
        self.pick("A版", "Peek A")
    }

    pub fn fade_label(self) -> &'static str {
        self.pick("一致", "Fade")
    }

    pub fn fade_tip(self) -> &'static str {
        self.pick(
            "一致箇所の濃さを 0%（変更線のみ）〜100% で調整",
            "Adjust matched pixel opacity from 0% (changes only) to 100%",
        )
    }

    pub fn palette_label(self) -> &'static str {
        self.pick("配色", "Palette")
    }

    pub fn palette_name(self, p: crate::settings::OverlayPalette) -> &'static str {
        use crate::settings::OverlayPalette;
        match p {
            OverlayPalette::RedCyan => "Red/Cyan",
            OverlayPalette::MagentaCyan => "Mag/Cyan",
            OverlayPalette::OrangeBlue => self.pick("Org/Blue(色覚)", "Org/Blue(CUD)"),
        }
    }

    pub fn overlay_mode_badge(self, p: crate::settings::OverlayPalette, fade: u8) -> String {
        use crate::settings::OverlayPalette;
        let desc = match p {
            OverlayPalette::RedCyan => self.pick(
                "Red/Cyan（シアン＝Aのみ / レッド＝Bのみ）",
                "Red/Cyan (Cyan = A only / Red = B only)",
            ),
            OverlayPalette::MagentaCyan => self.pick(
                "Magenta/Cyan（シアン＝Aのみ / マゼンタ＝Bのみ）",
                "Magenta/Cyan (Cyan = A only / Magenta = B only)",
            ),
            OverlayPalette::OrangeBlue => self.pick(
                "Orange/Blue（ブルー＝Aのみ / オレンジ＝Bのみ・色覚配慮）",
                "Orange/Blue (Blue = A only / Orange = B only · CUD)",
            ),
        };
        if self.lang.is_ja() {
            format!("{desc}  一致 {fade}%")
        } else {
            format!("{desc}  Fade {fade}%")
        }
    }

    pub fn paste_a_tip(self) -> &'static str {
        self.pick("クリップボードから A に貼り付け (Ctrl+Shift+A)", "Paste clipboard into A (Ctrl+Shift+A)")
    }

    pub fn paste_b_tip(self) -> &'static str {
        self.pick("クリップボードから B に貼り付け (Ctrl+Shift+B)", "Paste clipboard into B (Ctrl+Shift+B)")
    }

    pub fn paste_btn(self) -> &'static str {
        self.pick("貼付", "Paste")
    }

    pub fn drop_paste_hint(self) -> &'static str {
        self.pick(
            "Ctrl+V でクリップボード画像を即比較（2 連打で A → B 自動割当）",
            "Press Ctrl+V to compare clipboard screenshots (2× Ctrl+V auto-fills A → B)",
        )
    }

    pub fn clipboard_doc_name(self, seq: u64) -> String {
        if self.lang.is_ja() {
            format!("クリップボード #{seq}")
        } else {
            format!("Clipboard #{seq}")
        }
    }

    pub fn toast_pasted_a(self) -> &'static str {
        self.pick(
            "クリップボードを A に貼り付けました（もう一度 Ctrl+V で B と比較）",
            "Pasted clipboard into A (press Ctrl+V again to compare with B)",
        )
    }

    pub fn toast_pasted_b(self) -> &'static str {
        self.pick(
            "クリップボードを B に貼り付けました",
            "Pasted clipboard into B",
        )
    }

    pub fn toast_pasted_shift(self) -> &'static str {
        self.pick(
            "旧 B を A へ移動し、新規クリップボードを B に貼り付けました",
            "Shifted B → A and pasted new clipboard into B",
        )
    }

    pub fn toast_clipboard_empty(self) -> &'static str {
        self.pick(
            "クリップボードに画像または対応ファイルがありません",
            "No image or supported file found in clipboard",
        )
    }

    // --- v0.3.0 deku-ux-kit & Folder Compare & HTML Report strings ---

    pub fn export_png_short(self) -> &'static str {
        "PNG"
    }

    pub fn export_html_btn(self) -> &'static str {
        "HTML"
    }

    pub fn export_html_tip(self) -> &'static str {
        self.pick(
            "差分レポート HTML（印刷 PDF 対応）を書き出す (Ctrl+Shift+E)",
            "Export self-contained printable HTML diff report (Ctrl+Shift+E)",
        )
    }

    pub fn folder_btn(self) -> &'static str {
        self.pick("フォルダ", "Folders")
    }

    pub fn folder_tip(self) -> &'static str {
        self.pick(
            "フォルダ丸ごと一括比較を開く (Ctrl+Shift+F)",
            "Open Folder Batch Compare (Ctrl+Shift+F)",
        )
    }

    pub fn palette_tip(self) -> &'static str {
        self.pick("コマンドパレットを開く (Ctrl+K)", "Open Command Palette (Ctrl+K)")
    }

    pub fn try_sample_btn(self) -> &'static str {
        self.pick("サンプル図面で比較を試す", "Try Sample Drawings")
    }

    pub fn try_sample_tip(self) -> &'static str {
        self.pick(
            "改訂前後のテスト図面を生成して即オーバーレイ比較を体験",
            "Generate Before/After demo drawings and inspect visual diff immediately",
        )
    }

    pub fn compare_folders_btn(self) -> &'static str {
        self.pick("フォルダ一括比較", "Compare Folders")
    }

    pub fn shortcut_open_label(self) -> &'static str {
        self.pick("ファイルを開く", "Open File")
    }

    pub fn shortcut_palette_label(self) -> &'static str {
        self.pick("コマンド検索", "Commands")
    }

    pub fn shortcut_paste_label(self) -> &'static str {
        self.pick("貼付比較", "Paste Diff")
    }

    pub fn toast_sample_loaded(self) -> &'static str {
        self.pick(
            "サンプル図面（Rev A / Rev B）を読み込みました",
            "Loaded sample drawings (Rev A / Rev B)",
        )
    }

    pub fn toast_cleared(self) -> &'static str {
        self.pick("比較をクリアしました", "Cleared workspace")
    }

    pub fn sendto_register_title(self) -> &'static str {
        self.pick("エクスプローラー「送る」に登録", "Register in Explorer 'Send to'")
    }

    pub fn sendto_unregister_title(self) -> &'static str {
        self.pick("エクスプローラー「送る」から解除", "Remove from Explorer 'Send to'")
    }

    pub fn sendto_register_sub(self) -> &'static str {
        self.pick(
            "2 ファイルまたは 2 フォルダを右クリック「送る」から即比較",
            "Right-click 2 files or 2 folders -> Send to -> KasaneDiff",
        )
    }

    pub fn sendto_unregister_sub(self) -> &'static str {
        self.pick(
            "登録済み — SendTo フォルダから KasaneDiff.lnk を削除",
            "Registered — remove KasaneDiff.lnk from Windows SendTo",
        )
    }

    pub fn toast_sendto_registered(self) -> &'static str {
        self.pick(
            "エクスプローラー「送る」へ KasaneDiff を登録しました",
            "Registered KasaneDiff in Explorer 'Send to'",
        )
    }

    pub fn toast_sendto_unregistered(self) -> &'static str {
        self.pick(
            "エクスプローラー「送る」から KasaneDiff を解除しました",
            "Removed KasaneDiff from Explorer 'Send to'",
        )
    }

    pub fn palette_placeholder(self) -> &'static str {
        self.pick(
            "コマンドを検索... (フォルダ, HTML, サンプル, 送る, Dark)",
            "Search commands... (folder, HTML, sample, SendTo, dark)",
        )
    }

    pub fn palette_empty(self) -> &'static str {
        self.pick("一致するコマンドがありません", "No matching commands")
    }

    pub fn palette_hint_nav(self) -> &'static str {
        self.pick("↑↓ 移動", "↑↓ Navigate")
    }

    pub fn palette_hint_run(self) -> &'static str {
        self.pick("Enter 実行", "Enter Run")
    }

    pub fn palette_hint_close(self) -> &'static str {
        self.pick("Esc 閉じる", "Esc Close")
    }

    pub fn folder_modal_title(self) -> &'static str {
        self.pick("フォルダ丸ごと一括比較", "Folder Batch Compare")
    }

    pub fn folder_modal_desc(self) -> &'static str {
        self.pick(
            "改訂前フォルダ A と改訂後フォルダ B を選択して、同名の画像・PDF を一括比較します。",
            "Select Base Folder A and Revised Folder B to batch-compare matching images and PDFs.",
        )
    }

    pub fn folder_a_label(self) -> &'static str {
        self.pick("改訂前フォルダ A", "Base Folder A")
    }

    pub fn folder_b_label(self) -> &'static str {
        self.pick("改訂後フォルダ B", "Revised Folder B")
    }

    pub fn folder_select_btn(self) -> &'static str {
        self.pick("選択...", "Browse...")
    }

    pub fn folder_not_selected(self) -> &'static str {
        self.pick("フォルダ未選択", "Not selected")
    }

    pub fn folder_start_btn(self) -> &'static str {
        self.pick("一括比較を開始", "Start Batch Compare")
    }

    pub fn folder_dialog_a(self) -> &'static str {
        self.pick("改訂前フォルダ (A) を選択", "Select Base Folder (A)")
    }

    pub fn folder_dialog_b(self) -> &'static str {
        self.pick("改訂後フォルダ (B) を選択", "Select Revised Folder (B)")
    }

    pub fn folder_panel_title(self) -> &'static str {
        self.pick("フォルダ比較", "Folder Diff")
    }

    pub fn folder_filter_diff_only(self) -> &'static str {
        self.pick("差分ありのみ", "Diff Only")
    }

    pub fn folder_change_btn(self) -> &'static str {
        self.pick("変更", "Change")
    }

    pub fn folder_prev_tip(self) -> &'static str {
        self.pick("前のペアへ ([)", "Previous pair ([)")
    }

    pub fn folder_next_tip(self) -> &'static str {
        self.pick("次のペアへ (])", "Next pair (])")
    }

    pub fn folder_status_diff(self) -> &'static str {
        self.pick("差分", "Diff")
    }

    pub fn folder_status_same(self) -> &'static str {
        self.pick("一致", "Same")
    }

    pub fn folder_status_only_a(self) -> &'static str {
        self.pick("Aのみ", "A only")
    }

    pub fn folder_status_only_b(self) -> &'static str {
        self.pick("Bのみ", "B only")
    }

    pub fn folder_status_err(self) -> &'static str {
        self.pick("エラー", "Error")
    }

    pub fn folder_status_pending(self) -> &'static str {
        self.pick("解析中", "Scan")
    }

    pub fn folder_empty_list(self) -> &'static str {
        self.pick("表示する項目がありません", "No files match the current filter")
    }

    pub fn folder_scanning_progress(self, done: usize, total: usize) -> String {
        if self.lang.is_ja() {
            format!("スキャン中 {done}/{total}...")
        } else {
            format!("Scanning {done}/{total}...")
        }
    }

    pub fn folder_toast_done(self, diff: usize, total: usize) -> String {
        if self.lang.is_ja() {
            format!("フォルダ比較完了: {total} 件中 {diff} 件に差分あり")
        } else {
            format!("Folder compare complete: {diff} of {total} files have differences")
        }
    }

    pub fn folder_drop_only_one_hint(self) -> &'static str {
        self.pick(
            "フォルダ A に設定しました。フォルダ B を選択して一括比較を開始できます。",
            "Assigned to Folder A. Select Folder B to start batch comparison.",
        )
    }

    pub fn dialog_save_html_title(self) -> &'static str {
        self.pick(
            "差分レポート (HTML) を保存",
            "Export Diff Report (HTML)",
        )
    }

    pub fn toast_html_exporting(self) -> &'static str {
        self.pick("HTML レポートを生成中...", "Generating HTML report...")
    }

    pub fn toast_html_saved_prefix(self) -> &'static str {
        self.pick("HTML レポートを書き出しました: ", "Exported HTML report: ")
    }
}
