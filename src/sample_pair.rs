use std::fs;
use std::path::{Path, PathBuf};

use image::{Rgba, RgbaImage};

const SAMPLE_W: u32 = 960;
const SAMPLE_H: u32 = 640;

const BG: Rgba<u8> = Rgba([248, 250, 252, 255]);
const GRID: Rgba<u8> = Rgba([226, 232, 240, 255]);
const INK: Rgba<u8> = Rgba([30, 41, 59, 255]);
const INK_MUTED: Rgba<u8> = Rgba([100, 116, 139, 255]);
const FILL_BLOCK: Rgba<u8> = Rgba([241, 245, 249, 255]);
const TRACE: Rgba<u8> = Rgba([15, 23, 42, 255]);
const PAD_FILL: Rgba<u8> = Rgba([203, 213, 225, 255]);

/// Generates a pair of synthetic technical drawing PNGs (`sample-drawing-revA.png` and
/// `sample-drawing-revB.png`) in `%TEMP%\KasaneDiff\` with 3 spatially separated intentional
/// engineering revisions so first-time users can immediately experience visual overlay diffing
/// and the diff checklist.
pub fn generate_sample_pair() -> Result<(PathBuf, PathBuf), String> {
    let dir = std::env::temp_dir().join("KasaneDiff");
    generate_sample_pair_in(&dir)
}

/// Generates the Before/After sample drawing pair inside a caller-specified directory.
pub fn generate_sample_pair_in(dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    fs::create_dir_all(dir)
        .map_err(|e| format!("Failed to create sample directory '{}': {e}", dir.display()))?;
    let path_a = dir.join("sample-drawing-revA.png");
    let path_b = dir.join("sample-drawing-revB.png");

    let img_a = build_drawing(false);
    let img_b = build_drawing(true);

    img_a
        .save(&path_a)
        .map_err(|e| format!("Failed to write sample A '{}': {e}", path_a.display()))?;
    img_b
        .save(&path_b)
        .map_err(|e| format!("Failed to write sample B '{}': {e}", path_b.display()))?;

    Ok((path_a, path_b))
}

fn build_drawing(is_rev_b: bool) -> RgbaImage {
    let mut img = RgbaImage::from_pixel(SAMPLE_W, SAMPLE_H, BG);

    // Subtle engineering grid (40 px pitch)
    for x in (40..SAMPLE_W).step_by(40) {
        draw_vline(&mut img, x, 24, SAMPLE_H - 24, GRID);
    }
    for y in (40..SAMPLE_H).step_by(40) {
        draw_hline(&mut img, 24, SAMPLE_W - 24, y, GRID);
    }

    // Outer technical drawing border
    draw_rect_outline(&mut img, 24, 24, SAMPLE_W - 48, SAMPLE_H - 48, 2, INK);
    draw_rect_outline(&mut img, 30, 30, SAMPLE_W - 60, SAMPLE_H - 60, 1, INK_MUTED);

    // Main PCB / mechanical housing outline
    draw_rect_outline(&mut img, 80, 76, 800, 410, 3, INK);

    // Four corner mounting holes
    for (cx, cy) in [(112, 108), (848, 108), (112, 454), (848, 454)] {
        draw_circle_outline(&mut img, cx, cy, 14, 2, INK);
        draw_hline(&mut img, cx - 20, cx + 20, cy, INK_MUTED);
        draw_vline(&mut img, cx, cy - 20, cy + 20, INK_MUTED);
    }

    // Left block: Power regulator module (U1)
    fill_rect(&mut img, 150, 150, 150, 110, FILL_BLOCK);
    draw_rect_outline(&mut img, 150, 150, 150, 110, 2, INK);
    draw_text(&mut img, 174, 178, "U1 REG", 3, INK);
    draw_text(&mut img, 174, 214, "3.3V OUT", 2, INK_MUTED);

    // Center block: MCU Controller (U2)
    fill_rect(&mut img, 390, 155, 190, 150, FILL_BLOCK);
    draw_rect_outline(&mut img, 390, 155, 190, 150, 2, INK);
    draw_text(&mut img, 434, 196, "U2 MCU", 3, INK);
    draw_text(&mut img, 424, 238, "STM32-DEMO", 2, INK_MUTED);
    // IC pins top & bottom
    for i in 0..6 {
        let px = 415 + i * 28;
        fill_rect(&mut img, px, 143, 10, 12, PAD_FILL);
        draw_rect_outline(&mut img, px, 143, 10, 12, 1, INK);
        fill_rect(&mut img, px, 305, 10, 12, PAD_FILL);
        draw_rect_outline(&mut img, px, 305, 10, 12, 1, INK);
    }

    // Right block: Header Connector (CN1)
    fill_rect(&mut img, 710, 160, 110, 190, FILL_BLOCK);
    draw_rect_outline(&mut img, 710, 160, 110, 190, 2, INK);
    draw_text(&mut img, 736, 176, "CN1", 3, INK);
    for i in 0..5 {
        let py = 216 + i * 24;
        draw_circle_outline(&mut img, 742, py, 6, 2, INK);
        draw_text(&mut img, 760, py - 6, &format!("P{}", i + 1), 2, INK_MUTED);
    }

    // Shared traces: U1 -> U2 power rail
    draw_thick_hline(&mut img, 300, 390, 190, 3, TRACE);
    draw_thick_hline(&mut img, 300, 390, 224, 3, TRACE);

    // Shared bottom reference line & dimension markers
    draw_hline(&mut img, 150, 820, 420, INK_MUTED);
    draw_vline(&mut img, 150, 412, 428, INK_MUTED);
    draw_vline(&mut img, 820, 412, 428, INK_MUTED);
    draw_text(&mut img, 438, 430, "120.0 MM", 2, INK_MUTED);

    // =========================================================================
    // Intentional Diff #1 (Top-Left area):
    // Rev A has a single resistor R1; Rev B adds decoupling capacitor C12 + test pad
    // =========================================================================
    if !is_rev_b {
        draw_rect_outline(&mut img, 170, 310, 76, 34, 2, INK);
        draw_text(&mut img, 194, 320, "R1", 2, INK);
        draw_thick_hline(&mut img, 140, 170, 327, 2, TRACE);
        draw_thick_hline(&mut img, 246, 290, 327, 2, TRACE);
    } else {
        // Shifted R1 + newly added C12 decoupling stage and test point TP1
        draw_rect_outline(&mut img, 156, 302, 68, 30, 2, INK);
        draw_text(&mut img, 178, 310, "R1", 2, INK);
        draw_rect_outline(&mut img, 240, 302, 74, 30, 2, INK);
        draw_text(&mut img, 256, 310, "C12", 2, INK);
        draw_circle_outline(&mut img, 276, 360, 12, 3, INK);
        draw_text(&mut img, 296, 353, "TP1", 2, INK);
        draw_thick_hline(&mut img, 140, 156, 317, 2, TRACE);
        draw_thick_hline(&mut img, 224, 240, 317, 2, TRACE);
        draw_thick_vline(&mut img, 276, 332, 348, 2, TRACE);
    }

    // =========================================================================
    // Intentional Diff #2 (Center-Right routing between U2 MCU and CN1):
    // Rev A routes straight bus; Rev B reroutes around keep-out zone with series filter
    // =========================================================================
    if !is_rev_b {
        draw_thick_hline(&mut img, 580, 710, 216, 3, TRACE);
        draw_thick_hline(&mut img, 580, 710, 240, 3, TRACE);
        draw_thick_hline(&mut img, 580, 710, 264, 3, TRACE);
    } else {
        draw_thick_hline(&mut img, 580, 622, 216, 3, TRACE);
        draw_thick_vline(&mut img, 622, 180, 216, 3, TRACE);
        draw_thick_hline(&mut img, 622, 676, 180, 3, TRACE);
        draw_thick_vline(&mut img, 676, 180, 216, 3, TRACE);
        draw_thick_hline(&mut img, 676, 710, 216, 3, TRACE);

        // Added EMI filter block FL1 on center lines
        fill_rect(&mut img, 616, 232, 64, 44, FILL_BLOCK);
        draw_rect_outline(&mut img, 616, 232, 64, 44, 2, INK);
        draw_text(&mut img, 630, 247, "FL1", 2, INK);
        draw_thick_hline(&mut img, 580, 616, 244, 3, TRACE);
        draw_thick_hline(&mut img, 680, 710, 244, 3, TRACE);
        draw_thick_hline(&mut img, 580, 616, 264, 3, TRACE);
        draw_thick_hline(&mut img, 680, 710, 264, 3, TRACE);
    }

    // =========================================================================
    // Title Block (Bottom-Center, clear of bottom-right Minimap & bottom-left Toast)
    // Intentional Diff #3: REV A -> REV B + QC Stamp
    // =========================================================================
    fill_rect(&mut img, 250, 506, 360, 92, FILL_BLOCK);
    draw_rect_outline(&mut img, 250, 506, 360, 92, 2, INK);
    draw_hline(&mut img, 250, 610, 544, INK);
    draw_vline(&mut img, 456, 506, 598, INK);
    draw_text(&mut img, 266, 518, "KASANEDIFF DEMO", 2, INK);
    draw_text(&mut img, 266, 560, "MAIN BOARD SCH", 2, INK_MUTED);

    if !is_rev_b {
        draw_text(&mut img, 474, 518, "REV A", 3, INK);
        draw_text(&mut img, 472, 562, "2026-01", 2, INK_MUTED);
    } else {
        draw_rect_outline(&mut img, 464, 512, 136, 28, 2, INK);
        draw_text(&mut img, 474, 518, "REV B", 3, INK);
        draw_text(&mut img, 472, 562, "2026-04", 2, INK);
        draw_rect_outline(&mut img, 566, 554, 34, 34, 2, INK);
        draw_text(&mut img, 572, 565, "OK", 2, INK);
    }

    img
}

fn put(img: &mut RgbaImage, x: u32, y: u32, c: Rgba<u8>) {
    if x < img.width() && y < img.height() {
        img.put_pixel(x, y, c);
    }
}

fn fill_rect(img: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, c: Rgba<u8>) {
    let x1 = (x + w).min(img.width());
    let y1 = (y + h).min(img.height());
    for py in y..y1 {
        for px in x..x1 {
            img.put_pixel(px, py, c);
        }
    }
}

fn draw_hline(img: &mut RgbaImage, x0: u32, x1: u32, y: u32, c: Rgba<u8>) {
    if y >= img.height() {
        return;
    }
    let start = x0.min(x1);
    let end = x0.max(x1).min(img.width().saturating_sub(1));
    for x in start..=end {
        img.put_pixel(x, y, c);
    }
}

fn draw_vline(img: &mut RgbaImage, x: u32, y0: u32, y1: u32, c: Rgba<u8>) {
    if x >= img.width() {
        return;
    }
    let start = y0.min(y1);
    let end = y0.max(y1).min(img.height().saturating_sub(1));
    for y in start..=end {
        img.put_pixel(x, y, c);
    }
}

fn draw_thick_hline(img: &mut RgbaImage, x0: u32, x1: u32, y: u32, thickness: u32, c: Rgba<u8>) {
    let half = thickness / 2;
    for dy in 0..thickness {
        if let Some(yy) = (y + dy).checked_sub(half) {
            draw_hline(img, x0, x1, yy, c);
        }
    }
}

fn draw_thick_vline(img: &mut RgbaImage, x: u32, y0: u32, y1: u32, thickness: u32, c: Rgba<u8>) {
    let half = thickness / 2;
    for dx in 0..thickness {
        if let Some(xx) = (x + dx).checked_sub(half) {
            draw_vline(img, xx, y0, y1, c);
        }
    }
}

fn draw_rect_outline(
    img: &mut RgbaImage,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    thickness: u32,
    c: Rgba<u8>,
) {
    for t in 0..thickness {
        draw_hline(img, x, x + w, y + t, c);
        draw_hline(img, x, x + w, (y + h).saturating_sub(t), c);
        draw_vline(img, x + t, y, y + h, c);
        draw_vline(img, (x + w).saturating_sub(t), y, y + h, c);
    }
}

fn draw_circle_outline(
    img: &mut RgbaImage,
    cx: u32,
    cy: u32,
    radius: u32,
    thickness: u32,
    c: Rgba<u8>,
) {
    let r_outer = radius as i32;
    let r_inner = (radius.saturating_sub(thickness)) as i32;
    let r_outer_sq = r_outer * r_outer;
    let r_inner_sq = r_inner * r_inner;
    for dy in -r_outer..=r_outer {
        for dx in -r_outer..=r_outer {
            let d2 = dx * dx + dy * dy;
            if d2 <= r_outer_sq && d2 >= r_inner_sq {
                let px = cx as i32 + dx;
                let py = cy as i32 + dy;
                if px >= 0 && py >= 0 {
                    put(img, px as u32, py as u32, c);
                }
            }
        }
    }
}

/// Minimal 5x7 uppercase ASCII bitmap font for crisp, zero-dependency engineering labels.
fn draw_text(img: &mut RgbaImage, x: u32, y: u32, text: &str, scale: u32, c: Rgba<u8>) {
    let s = scale.max(1);
    let mut cursor_x = x;
    for ch in text.chars() {
        let rows = glyph_5x7(ch.to_ascii_uppercase());
        for (ry, &bits) in rows.iter().enumerate() {
            for rx in 0..5u32 {
                if (bits >> (4 - rx)) & 1 == 1 {
                    fill_rect(img, cursor_x + rx * s, y + ry as u32 * s, s, s, c);
                }
            }
        }
        cursor_x += 6 * s;
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x0E, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x0E],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        _ => [0x00; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff_engine::{OverlayStyle, compute_diff};
    use crate::loader::load_document;

    #[test]
    fn generates_valid_sample_pair_with_multiple_diff_regions() {
        let dir = std::env::temp_dir().join(format!(
            "kasanediff_sample_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let (path_a, path_b) = generate_sample_pair_in(&dir).unwrap();
        assert!(path_a.is_file());
        assert!(path_b.is_file());

        let doc_a = load_document(&path_a, 0, 200).unwrap();
        let doc_b = load_document(&path_b, 0, 200).unwrap();
        assert_eq!(doc_a.dimensions(), (SAMPLE_W, SAMPLE_H));
        assert_eq!(doc_b.dimensions(), (SAMPLE_W, SAMPLE_H));

        let analysis = compute_diff(&doc_a.rgba, &doc_b.rgba, 0, 0, 16, OverlayStyle::default());
        assert!(
            analysis.regions.len() >= 3,
            "expected at least 3 distinct diff regions in sample pair, got {}",
            analysis.regions.len()
        );
        assert!(analysis.diff_percent > 0.1 && analysis.diff_percent < 15.0);

        let _ = fs::remove_dir_all(&dir);
    }
}
