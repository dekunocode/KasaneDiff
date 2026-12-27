use std::fmt::Write as _;

use image::codecs::png::PngEncoder;
use image::{ColorType, ImageEncoder, RgbaImage};

use crate::diff_engine::{DiffMode, DiffRect};
use crate::folder_diff::FolderPairStatus;
use crate::i18n::ResolvedLang;
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const SINGLE_REPORT_MAX_IMG_WIDTH: u32 = 1600;
pub const FOLDER_REPORT_MAX_IMG_WIDTH: u32 = 1100;

/// Strict HTML entity escaping to prevent XSS when embedding arbitrary filenames or paths.
pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Pure-Rust RFC 4648 standard Base64 encoder (zero extra crates).
pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i + 3 <= input.len() {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8) | (input[i + 2] as u32);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        out.push(TABLE[(n & 0x3F) as usize] as char);
        i += 3;
    }
    let rem = input.len() - i;
    if rem == 1 {
        let n = (input[i] as u32) << 16;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rem == 2 {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        out.push('=');
    }
    out
}

/// Encodes an `RgbaImage` as a self-contained `data:image/png;base64,...` URI,
/// proportionally downscaling if `width > max_width` to keep HTML reports fast and printable.
pub fn encode_png_data_uri(img: &RgbaImage, max_width: u32) -> Result<String, String> {
    let owned;
    let target: &RgbaImage = if img.width() > max_width && max_width > 0 {
        let scale = max_width as f64 / img.width() as f64;
        let new_h = ((img.height() as f64) * scale).round().max(1.0) as u32;
        owned = image::imageops::thumbnail(img, max_width, new_h);
        &owned
    } else {
        img
    };

    let mut png_bytes = Vec::new();
    let encoder = PngEncoder::new(&mut png_bytes);
    encoder
        .write_image(
            target.as_raw(),
            target.width(),
            target.height(),
            ColorType::Rgba8.into(),
        )
        .map_err(|e| format!("Failed to encode PNG for HTML report: {e}"))?;

    let mut uri = String::with_capacity(22 + png_bytes.len().div_ceil(3) * 4);
    uri.push_str("data:image/png;base64,");
    uri.push_str(&encode_base64(&png_bytes));
    Ok(uri)
}

pub struct SinglePairReportData {
    pub lang: ResolvedLang,
    pub generated_at: String,
    pub name_a: String,
    pub path_a: String,
    pub dims_a: (u32, u32),
    pub name_b: String,
    pub path_b: String,
    pub dims_b: (u32, u32),
    pub mode: DiffMode,
    pub threshold: u8,
    pub offset_b: (i32, i32),
    pub diff_percent: f32,
    pub diff_pixels: u64,
    pub regions: Vec<DiffRect>,
    pub checked_flags: Vec<bool>,
    pub diff_image: RgbaImage,
}

pub struct FolderReportEntryData {
    pub rel_path: String,
    pub status: FolderPairStatus,
    pub diff_percent: Option<f32>,
    pub diff_regions: usize,
    pub diff_pixels: u64,
    pub reviewed: bool,
    pub error_msg: Option<String>,
    /// Pre-encoded `data:image/png;base64,...` URI so full-resolution `RgbaImage`s are
    /// never accumulated in memory across a large folder batch.
    pub diff_image_data_uri: Option<String>,
}

pub struct FolderReportData {
    pub lang: ResolvedLang,
    pub generated_at: String,
    pub dir_a: String,
    pub dir_b: String,
    pub threshold: u8,
    pub entries: Vec<FolderReportEntryData>,
}

fn mode_label(mode: DiffMode, is_ja: bool) -> &'static str {
    match (mode, is_ja) {
        (DiffMode::RedBlue, true) => "赤青オーバーレイ",
        (DiffMode::RedBlue, false) => "Red/Blue Overlay",
        (DiffMode::Swipe, true) => "スワイプ比較",
        (DiffMode::Swipe, false) => "Swipe Split",
        (DiffMode::SideBySide, true) => "並べて比較",
        (DiffMode::SideBySide, false) => "Side-by-Side",
        (DiffMode::Blink, true) => "ブリンク比較",
        (DiffMode::Blink, false) => "Blink",
        (DiffMode::Heatmap, true) => "ヒートマップ",
        (DiffMode::Heatmap, false) => "Heatmap",
    }
}

fn shared_css() -> &'static str {
    r#"
* { box-sizing: border-box; }
body {
  margin: 0;
  padding: 24px;
  font-family: "Segoe UI", "Yu Gothic UI", "Meiryo", system-ui, -apple-system, sans-serif;
  background: #f8fafc;
  color: #0f172a;
  line-height: 1.5;
}
.container { max-width: 1120px; margin: 0 auto; }
.header {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 16px;
  padding-bottom: 16px;
  border-bottom: 2px solid #0891b2;
  margin-bottom: 20px;
}
.title { margin: 0; font-size: 22px; font-weight: 700; color: #0f172a; }
.meta { margin: 4px 0 0; font-size: 12px; color: #475569; }
.print-btn {
  padding: 8px 14px;
  border-radius: 6px;
  border: 1px solid #0891b2;
  background: #0891b2;
  color: #ffffff;
  font-size: 13px;
  font-weight: 600;
  cursor: pointer;
  white-space: nowrap;
}
.print-btn:hover { background: #0e7490; }
.kpi-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
  gap: 12px;
  margin-bottom: 20px;
}
.kpi {
  background: #ffffff;
  border: 1px solid #cbd5e1;
  border-radius: 8px;
  padding: 12px 14px;
  break-inside: avoid;
}
.kpi-label { font-size: 11px; color: #64748b; text-transform: uppercase; letter-spacing: 0.04em; }
.kpi-value { font-size: 20px; font-weight: 700; margin-top: 2px; color: #0f172a; }
.kpi-value.diff { color: #e11d48; }
.kpi-value.ok { color: #059669; }
.kpi-value.accent { color: #0891b2; }
.card {
  background: #ffffff;
  border: 1px solid #cbd5e1;
  border-radius: 8px;
  padding: 16px;
  margin-bottom: 18px;
  break-inside: avoid;
}
.card h2 { margin: 0 0 12px; font-size: 15px; color: #0f172a; }
.info-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 12px;
  margin-bottom: 18px;
}
.slot-box {
  background: #ffffff;
  border: 1px solid #cbd5e1;
  border-left: 4px solid #0891b2;
  border-radius: 8px;
  padding: 12px 14px;
  break-inside: avoid;
}
.slot-box.slot-b { border-left-color: #e11d48; }
.slot-tag { font-size: 11px; font-weight: 700; color: #475569; }
.slot-name { font-size: 14px; font-weight: 600; margin: 2px 0; word-break: break-all; }
.slot-path { font-size: 11px; color: #64748b; word-break: break-all; }
.diff-img-wrap {
  background: #0f172a;
  border-radius: 6px;
  padding: 8px;
  text-align: center;
}
.diff-img {
  max-width: 100%;
  height: auto;
  display: block;
  margin: 0 auto;
  border-radius: 4px;
}
table { width: 100%; border-collapse: collapse; font-size: 12.5px; }
th, td {
  text-align: left;
  padding: 8px 10px;
  border-bottom: 1px solid #e2e8f0;
  vertical-align: middle;
}
th { background: #f1f5f9; color: #334155; font-weight: 600; }
.badge {
  display: inline-block;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 600;
}
.badge-diff { background: #ffe4e6; color: #be123c; }
.badge-same { background: #d1fae5; color: #047857; }
.badge-only-a { background: #cffafe; color: #0e7490; }
.badge-only-b { background: #fce7f3; color: #be185d; }
.badge-err { background: #fee2e2; color: #b91c1c; }
.badge-checked { background: #d1fae5; color: #047857; }
.badge-pending { background: #f1f5f9; color: #475569; }
.footer { margin-top: 20px; font-size: 11px; color: #64748b; text-align: right; }
@media print {
  @page { size: A4; margin: 12mm; }
  body { background: #ffffff; padding: 0; -webkit-print-color-adjust: exact; print-color-adjust: exact; }
  .no-print { display: none !important; }
  .card, .kpi, .slot-box, tr { break-inside: avoid; page-break-inside: avoid; }
}
"#
}

/// Generates a self-contained single-file HTML report (with Base64 PNG & `@media print` CSS)
/// for a single A/B pair comparison.
pub fn generate_single_pair_html(data: &SinglePairReportData) -> Result<String, String> {
    let is_ja = data.lang.is_ja();
    let img_uri = encode_png_data_uri(&data.diff_image, SINGLE_REPORT_MAX_IMG_WIDTH)?;
    let reviewed_cnt = data.checked_flags.iter().filter(|&&v| v).count();
    let total_regions = data.regions.len();

    let title = if is_ja {
        "KasaneDiff 差分検査レポート"
    } else {
        "KasaneDiff Visual Diff Report"
    };
    let print_lbl = if is_ja {
        "印刷 / PDF 保存"
    } else {
        "Print / Save PDF"
    };

    let mut html = String::with_capacity(img_uri.len() + 4096);
    let _ = write!(
        html,
        r#"<!DOCTYPE html>
<html lang="{lang_attr}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} — {name_a} vs {name_b}</title>
<style>{css}</style>
</head>
<body>
<div class="container">
  <div class="header">
    <div>
      <h1 class="title">{title}</h1>
      <p class="meta">KasaneDiff v{ver} &middot; {gen_at} &middot; {mode_lbl} &middot; {sens_lbl}: {thresh} &middot; B Offset: ({dx:+}, {dy:+})</p>
    </div>
    <button class="print-btn no-print" onclick="window.print()">{print_lbl}</button>
  </div>

  <div class="info-grid">
    <div class="slot-box">
      <div class="slot-tag">{slot_a_tag} ({wa}&times;{ha})</div>
      <div class="slot-name">{name_a}</div>
      <div class="slot-path">{path_a}</div>
    </div>
    <div class="slot-box slot-b">
      <div class="slot-tag">{slot_b_tag} ({wb}&times;{hb})</div>
      <div class="slot-name">{name_b}</div>
      <div class="slot-path">{path_b}</div>
    </div>
  </div>

  <div class="kpi-grid">
    <div class="kpi">
      <div class="kpi-label">{kpi_diff_pct}</div>
      <div class="kpi-value {diff_cls}">{diff_pct:.2}%</div>
    </div>
    <div class="kpi">
      <div class="kpi-label">{kpi_diff_px}</div>
      <div class="kpi-value">{diff_px}</div>
    </div>
    <div class="kpi">
      <div class="kpi-label">{kpi_regions}</div>
      <div class="kpi-value accent">{total_regions}</div>
    </div>
    <div class="kpi">
      <div class="kpi-label">{kpi_reviewed}</div>
      <div class="kpi-value {rev_cls}">{reviewed_cnt} / {total_regions}</div>
    </div>
  </div>

  <div class="card">
    <h2>{visual_heading}</h2>
    <div class="diff-img-wrap">
      <img class="diff-img" src="{img_uri}" alt="Diff preview">
    </div>
  </div>
"#,
        lang_attr = if is_ja { "ja" } else { "en" },
        title = escape_html(title),
        name_a = escape_html(&data.name_a),
        name_b = escape_html(&data.name_b),
        css = shared_css(),
        ver = escape_html(CURRENT_VERSION),
        gen_at = escape_html(&data.generated_at),
        mode_lbl = escape_html(mode_label(data.mode, is_ja)),
        sens_lbl = if is_ja { "感度" } else { "Sensitivity" },
        thresh = data.threshold,
        dx = data.offset_b.0,
        dy = data.offset_b.1,
        print_lbl = escape_html(print_lbl),
        slot_a_tag = if is_ja { "比較元 A" } else { "Base A" },
        wa = data.dims_a.0,
        ha = data.dims_a.1,
        path_a = escape_html(&data.path_a),
        slot_b_tag = if is_ja { "比較先 B" } else { "Revised B" },
        wb = data.dims_b.0,
        hb = data.dims_b.1,
        path_b = escape_html(&data.path_b),
        kpi_diff_pct = if is_ja { "差分率" } else { "Diff Ratio" },
        diff_cls = if data.diff_pixels > 0 { "diff" } else { "ok" },
        diff_pct = data.diff_percent,
        kpi_diff_px = if is_ja { "差分ピクセル" } else { "Diff Pixels" },
        diff_px = data.diff_pixels,
        kpi_regions = if is_ja { "検出領域数" } else { "Diff Regions" },
        kpi_reviewed = if is_ja { "確認済み" } else { "Reviewed" },
        rev_cls = if total_regions == 0 || reviewed_cnt == total_regions {
            "ok"
        } else {
            ""
        },
        visual_heading = if is_ja { "ビジュアル差分" } else { "Visual Diff" },
        img_uri = img_uri,
    );

    // Diff regions checklist table
    let table_heading = if is_ja {
        "差分チェックリスト明細"
    } else {
        "Diff Regions Checklist"
    };
    let _ = write!(html, "  <div class=\"card\">\n    <h2>{table_heading}</h2>\n");
    if data.regions.is_empty() {
        let empty_msg = if is_ja {
            "差分領域は検出されませんでした。"
        } else {
            "No difference regions were detected."
        };
        let _ = writeln!(html, "    <p>{empty_msg}</p>");
    } else {
        let (h_id, h_pos, h_size, h_px, h_state) = if is_ja {
            ("#", "座標 (x, y)", "サイズ", "差分 px", "確認状態")
        } else {
            ("#", "Position (x, y)", "Size", "Diff px", "Status")
        };
        let _ = write!(
            html,
            "    <table>\n      <thead><tr><th>{h_id}</th><th>{h_pos}</th><th>{h_size}</th><th>{h_px}</th><th>{h_state}</th></tr></thead>\n      <tbody>\n"
        );
        for (idx, r) in data.regions.iter().enumerate() {
            let checked = data.checked_flags.get(idx).copied().unwrap_or(false);
            let (badge_cls, badge_txt) = match (checked, is_ja) {
                (true, true) => ("badge-checked", "✓ 確認済"),
                (true, false) => ("badge-checked", "✓ Reviewed"),
                (false, true) => ("badge-pending", "未確認"),
                (false, false) => ("badge-pending", "Pending"),
            };
            let _ = writeln!(
                html,
                "        <tr><td>#{}</td><td>({}, {})</td><td>{}&times;{}</td><td>{}</td><td><span class=\"badge {}\">{}</span></td></tr>",
                idx + 1,
                r.x,
                r.y,
                r.w,
                r.h,
                r.diff_pixels,
                badge_cls,
                badge_txt
            );
        }
        html.push_str("      </tbody>\n    </table>\n");
    }
    html.push_str("  </div>\n");
    let _ = write!(
        html,
        "  <div class=\"footer\">Generated offline by KasaneDiff v{}</div>\n</div>\n</body>\n</html>\n",
        escape_html(CURRENT_VERSION)
    );
    Ok(html)
}

/// Generates a self-contained single-file HTML report for a Folder Batch Comparison session,
/// including summary KPIs, full status table, and embedded Base64 diff images for modified pairs.
pub fn generate_folder_report_html(data: &FolderReportData) -> Result<String, String> {
    let is_ja = data.lang.is_ja();
    let total = data.entries.len();
    let diff_cnt = data
        .entries
        .iter()
        .filter(|e| e.status == FolderPairStatus::Different)
        .count();
    let same_cnt = data
        .entries
        .iter()
        .filter(|e| e.status == FolderPairStatus::Identical)
        .count();
    let only_a_cnt = data
        .entries
        .iter()
        .filter(|e| e.status == FolderPairStatus::OnlyInA)
        .count();
    let only_b_cnt = data
        .entries
        .iter()
        .filter(|e| e.status == FolderPairStatus::OnlyInB)
        .count();
    let reviewed_cnt = data.entries.iter().filter(|e| e.reviewed).count();

    let title = if is_ja {
        "KasaneDiff フォルダ一括比較レポート"
    } else {
        "KasaneDiff Folder Batch Diff Report"
    };
    let print_lbl = if is_ja {
        "印刷 / PDF 保存"
    } else {
        "Print / Save PDF"
    };

    let mut html = String::with_capacity(8192);
    let _ = write!(
        html,
        r#"<!DOCTYPE html>
<html lang="{lang_attr}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>{css}</style>
</head>
<body>
<div class="container">
  <div class="header">
    <div>
      <h1 class="title">{title}</h1>
      <p class="meta">KasaneDiff v{ver} &middot; {gen_at} &middot; {sens_lbl}: {thresh}</p>
    </div>
    <button class="print-btn no-print" onclick="window.print()">{print_lbl}</button>
  </div>

  <div class="info-grid">
    <div class="slot-box">
      <div class="slot-tag">{folder_a_lbl}</div>
      <div class="slot-path">{dir_a}</div>
    </div>
    <div class="slot-box slot-b">
      <div class="slot-tag">{folder_b_lbl}</div>
      <div class="slot-path">{dir_b}</div>
    </div>
  </div>

  <div class="kpi-grid">
    <div class="kpi">
      <div class="kpi-label">{k_total}</div>
      <div class="kpi-value">{total}</div>
    </div>
    <div class="kpi">
      <div class="kpi-label">{k_diff}</div>
      <div class="kpi-value {diff_cls}">{diff_cnt}</div>
    </div>
    <div class="kpi">
      <div class="kpi-label">{k_same}</div>
      <div class="kpi-value ok">{same_cnt}</div>
    </div>
    <div class="kpi">
      <div class="kpi-label">{k_one_side}</div>
      <div class="kpi-value accent">{only_a_cnt} / {only_b_cnt}</div>
    </div>
    <div class="kpi">
      <div class="kpi-label">{k_rev}</div>
      <div class="kpi-value">{reviewed_cnt} / {total}</div>
    </div>
  </div>
"#,
        lang_attr = if is_ja { "ja" } else { "en" },
        title = escape_html(title),
        css = shared_css(),
        ver = escape_html(CURRENT_VERSION),
        gen_at = escape_html(&data.generated_at),
        sens_lbl = if is_ja { "感度" } else { "Sensitivity" },
        thresh = data.threshold,
        print_lbl = escape_html(print_lbl),
        folder_a_lbl = if is_ja { "改訂前フォルダ A" } else { "Base Folder A" },
        dir_a = escape_html(&data.dir_a),
        folder_b_lbl = if is_ja { "改訂後フォルダ B" } else { "Revised Folder B" },
        dir_b = escape_html(&data.dir_b),
        k_total = if is_ja { "対象ファイル" } else { "Total Files" },
        k_diff = if is_ja { "差分あり" } else { "Different" },
        diff_cls = if diff_cnt > 0 { "diff" } else { "ok" },
        k_same = if is_ja { "一致" } else { "Identical" },
        k_one_side = if is_ja { "Aのみ / Bのみ" } else { "Only A / B" },
        k_rev = if is_ja { "確認済み" } else { "Reviewed" },
    );

    // Summary Table
    let (tbl_title, h_file, h_status, h_pct, h_reg, h_rev) = if is_ja {
        (
            "比較結果一覧",
            "相対パス",
            "ステータス",
            "差分率",
            "領域数",
            "確認",
        )
    } else {
        (
            "Comparison Summary",
            "Relative Path",
            "Status",
            "Diff %",
            "Regions",
            "Reviewed",
        )
    };
    let _ = write!(
        html,
        "  <div class=\"card\">\n    <h2>{tbl_title}</h2>\n    <table>\n      <thead><tr><th>{h_file}</th><th>{h_status}</th><th>{h_pct}</th><th>{h_reg}</th><th>{h_rev}</th></tr></thead>\n      <tbody>\n"
    );

    for entry in &data.entries {
        let (st_cls, st_lbl) = match (entry.status, is_ja) {
            (FolderPairStatus::Different, true) => ("badge-diff", "差分あり"),
            (FolderPairStatus::Different, false) => ("badge-diff", "Different"),
            (FolderPairStatus::Identical, true) => ("badge-same", "一致"),
            (FolderPairStatus::Identical, false) => ("badge-same", "Identical"),
            (FolderPairStatus::OnlyInA, true) => ("badge-only-a", "Aのみ"),
            (FolderPairStatus::OnlyInA, false) => ("badge-only-a", "Only in A"),
            (FolderPairStatus::OnlyInB, true) => ("badge-only-b", "Bのみ"),
            (FolderPairStatus::OnlyInB, false) => ("badge-only-b", "Only in B"),
            (FolderPairStatus::Error, true) => ("badge-err", "エラー"),
            (FolderPairStatus::Error, false) => ("badge-err", "Error"),
            (FolderPairStatus::Pending, true) => ("badge-pending", "処理中"),
            (FolderPairStatus::Pending, false) => ("badge-pending", "Pending"),
        };
        let pct_str = entry
            .diff_percent
            .map(|p| format!("{p:.2}%"))
            .unwrap_or_else(|| "—".to_string());
        let reg_str = if entry.status == FolderPairStatus::Different {
            entry.diff_regions.to_string()
        } else {
            "—".to_string()
        };
        let (rev_cls, rev_lbl) = match (entry.reviewed, is_ja) {
            (true, true) => ("badge-checked", "✓ 確認済"),
            (true, false) => ("badge-checked", "✓ Reviewed"),
            (false, true) => ("badge-pending", "未確認"),
            (false, false) => ("badge-pending", "Pending"),
        };
        let err_suffix = entry
            .error_msg
            .as_deref()
            .map(|e| format!(" <small>({})</small>", escape_html(e)))
            .unwrap_or_default();

        let _ = writeln!(
            html,
            "        <tr><td>{}{}</td><td><span class=\"badge {}\">{}</span></td><td>{}</td><td>{}</td><td><span class=\"badge {}\">{}</span></td></tr>",
            escape_html(&entry.rel_path),
            err_suffix,
            st_cls,
            st_lbl,
            pct_str,
            reg_str,
            rev_cls,
            rev_lbl
        );
    }
    html.push_str("      </tbody>\n    </table>\n  </div>\n");

    // Visual diff cards for entries with embedded diff images
    for entry in &data.entries {
        if let Some(ref uri) = entry.diff_image_data_uri {
            let pct = entry.diff_percent.unwrap_or(0.0);
            let _ = write!(
                html,
                "  <div class=\"card\">\n    <h2>{} <span class=\"badge badge-diff\">&Delta; {:.2}% ({} px / {} {})</span></h2>\n    <div class=\"diff-img-wrap\"><img class=\"diff-img\" src=\"{}\" alt=\"{}\"></div>\n  </div>\n",
                escape_html(&entry.rel_path),
                pct,
                entry.diff_pixels,
                entry.diff_regions,
                if is_ja { "箇所" } else { "regions" },
                uri,
                escape_html(&entry.rel_path),
            );
        }
    }

    let _ = write!(
        html,
        "  <div class=\"footer\">Generated offline by KasaneDiff v{}</div>\n</div>\n</body>\n</html>\n",
        escape_html(CURRENT_VERSION)
    );
    Ok(html)
}

/// Formats the current local/UTC timestamp as `YYYY-MM-DD HH:MM UTC` without extra crates.
pub fn current_timestamp_string() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{min:02} UTC")
}

/// Howard Hinnant's civil-from-days algorithm (epoch 1970-01-01 = day 0).
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foob"), "Zm9vYg==");
        assert_eq!(encode_base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn html_escape_neutralizes_xss_payloads() {
        let payload = r#"<script>alert("xss" & 'evil')</script>"#;
        let escaped = escape_html(payload);
        assert!(!escaped.contains("<script>"));
        assert!(!escaped.contains("</script>"));
        assert_eq!(
            escaped,
            "&lt;script&gt;alert(&quot;xss&quot; &amp; &#39;evil&#39;)&lt;/script&gt;"
        );
    }

    #[test]
    fn single_pair_html_embeds_base64_png_print_css_and_escapes_xss() {
        let img = RgbaImage::from_pixel(16, 12, Rgba([238, 46, 64, 255]));
        let data = SinglePairReportData {
            lang: ResolvedLang::Ja,
            generated_at: "2026-04-01 12:00 UTC".into(),
            name_a: r#"<script>alert(1)</script>_revA.png"#.into(),
            path_a: r#"C:\proj\<b>A</b>\revA.png"#.into(),
            dims_a: (16, 12),
            name_b: "revB.png".into(),
            path_b: r#"C:\proj\B\revB.png"#.into(),
            dims_b: (16, 12),
            mode: DiffMode::RedBlue,
            threshold: 16,
            offset_b: (2, -1),
            diff_percent: 4.5,
            diff_pixels: 42,
            regions: vec![DiffRect {
                x: 2,
                y: 3,
                w: 8,
                h: 6,
                diff_pixels: 42,
            }],
            checked_flags: vec![true],
            diff_image: img,
        };

        let html = generate_single_pair_html(&data).unwrap();
        assert!(html.contains("data:image/png;base64,iVBORw0KGgo"));
        assert!(html.contains("@media print"));
        assert!(html.contains("4.50%"));
        assert!(html.contains("確認済"));
        assert!(!html.contains("<script>alert(1)</script>"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    }

    #[test]
    fn civil_from_days_formats_epoch_and_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_544), (2026, 4, 1));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29)); // leap day
    }

    #[test]
    fn folder_report_html_renders_summary_statuses_and_escapes_xss() {
        let img = RgbaImage::from_pixel(12, 12, Rgba([6, 182, 212, 255]));
        let uri = encode_png_data_uri(&img, FOLDER_REPORT_MAX_IMG_WIDTH).unwrap();
        let data = FolderReportData {
            lang: ResolvedLang::En,
            generated_at: "2026-04-01 12:00 UTC".into(),
            dir_a: r#"C:\dir\<img src=x onerror=alert(1)>"#.into(),
            dir_b: r#"C:\dir\revB"#.into(),
            threshold: 16,
            entries: vec![
                FolderReportEntryData {
                    rel_path: "sub/board_<evil>.png".into(),
                    status: FolderPairStatus::Different,
                    diff_percent: Some(3.25),
                    diff_regions: 2,
                    diff_pixels: 120,
                    reviewed: true,
                    error_msg: None,
                    diff_image_data_uri: Some(uri),
                },
                FolderReportEntryData {
                    rel_path: "same.png".into(),
                    status: FolderPairStatus::Identical,
                    diff_percent: Some(0.0),
                    diff_regions: 0,
                    diff_pixels: 0,
                    reviewed: false,
                    error_msg: None,
                    diff_image_data_uri: None,
                },
                FolderReportEntryData {
                    rel_path: "old_only.png".into(),
                    status: FolderPairStatus::OnlyInA,
                    diff_percent: None,
                    diff_regions: 0,
                    diff_pixels: 0,
                    reviewed: false,
                    error_msg: None,
                    diff_image_data_uri: None,
                },
            ],
        };

        let html = generate_folder_report_html(&data).unwrap();
        assert!(html.contains("KasaneDiff Folder Batch Diff Report"));
        assert!(html.contains("data:image/png;base64,iVBORw0KGgo"));
        assert!(html.contains("@media print"));
        assert!(html.contains("Different"));
        assert!(html.contains("Identical"));
        assert!(html.contains("Only in A"));
        assert!(!html.contains("<img src=x onerror=alert(1)>"));
        assert!(!html.contains("board_<evil>.png"));
        assert!(html.contains("board_&lt;evil&gt;.png"));
    }
}
