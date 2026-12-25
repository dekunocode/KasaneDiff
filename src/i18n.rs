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

    pub fn export_png(self) -> &'static str {
        self.pick("PNG保存", "Save PNG")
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

    pub fn update_tip(self) -> &'static str {
        self.pick("アップデート確認", "Check for updates")
    }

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
            "1-5:モード  矢印:1px補正(Shift:10px)  0:リセット  N/P:差分ジャンプ  B:枠  Space:ブリンク  F:全体  S:入替",
            "1-5:Mode  Arrows:1px(Shift:10px)  0:Reset  N/P:Jump Diff  B:Boxes  Space:Blink  F:Fit  S:Swap",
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

    pub fn update_modal_title(self) -> &'static str {
        self.pick("ソフトウェアの更新", "Software Update")
    }

    pub fn update_checking(self) -> &'static str {
        self.pick("最新バージョンを確認しています...", "Checking for updates...")
    }

    pub fn update_up_to_date(self) -> &'static str {
        self.pick("最新バージョンを使用中です。", "You are using the latest version.")
    }

    pub fn update_available_label(self) -> &'static str {
        self.pick("新しいバージョンが利用可能です", "A new version is available")
    }

    pub fn update_download_and_apply(self) -> &'static str {
        self.pick("ダウンロードして更新", "Download & Update")
    }

    pub fn update_recheck(self) -> &'static str {
        self.pick("再確認", "Check Again")
    }

    pub fn update_open_page(self) -> &'static str {
        self.pick("ダウンロードページを開く", "Open Download Page")
    }

    pub fn update_verifying(self) -> &'static str {
        self.pick("SHA-256 署名ハッシュを検証中...", "Verifying SHA-256 checksum...")
    }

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
}
