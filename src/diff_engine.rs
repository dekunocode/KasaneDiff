use std::collections::VecDeque;
use std::sync::Arc;

use gpui::RenderImage;
use image::{Rgba, RgbaImage};
use smallvec::smallvec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffMode {
    RedBlue = 0,
    Swipe = 1,
    SideBySide = 2,
    Blink = 3,
    Heatmap = 4,
}

impl DiffMode {
    #[cfg(test)]
    pub const ALL: [Self; 5] = [
        Self::RedBlue,
        Self::Swipe,
        Self::SideBySide,
        Self::Blink,
        Self::Heatmap,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub diff_pixels: usize,
}

impl DiffRect {
    pub fn right(self) -> u32 {
        self.x.saturating_add(self.w)
    }

    pub fn bottom(self) -> u32 {
        self.y.saturating_add(self.h)
    }

    pub fn center(self) -> (f32, f32) {
        (
            self.x as f32 + self.w as f32 * 0.5,
            self.y as f32 + self.h as f32 * 0.5,
        )
    }
}

#[derive(Debug, Clone)]
pub struct DiffAnalysis {
    pub canvas_w: u32,
    pub canvas_h: u32,
    pub red_blue: RgbaImage,
    pub heatmap: RgbaImage,
    pub diff_pixels: u64,
    pub diff_percent: f32,
    pub regions: Vec<DiffRect>,
}

/// Converts an `RgbaImage` into a GPUI `RenderImage` with BGRA channel ordering
/// (required on Windows per `gpui-windows-dev`).
pub fn rgba_to_render_image(img: &RgbaImage) -> Arc<RenderImage> {
    let w = img.width();
    let h = img.height();
    let raw = img.as_raw();
    let mut bgra = vec![0u8; raw.len()];
    for (src, dst) in raw
        .as_chunks::<4>()
        .0
        .iter()
        .zip(bgra.as_chunks_mut::<4>().0.iter_mut())
    {
        dst[0] = src[2]; // B
        dst[1] = src[1]; // G
        dst[2] = src[0]; // R
        dst[3] = src[3]; // A
    }
    let frame_img =
        RgbaImage::from_raw(w, h, bgra).expect("BGRA buffer length matches dimensions");
    Arc::new(RenderImage::new(smallvec![image::Frame::new(frame_img)]))
}

/// Flattens an RGBA pixel over white so semi-transparent PNGs compare consistently.
#[inline]
fn flatten_rgb(px: &[u8]) -> [u8; 3] {
    let a = px[3] as u32;
    if a == 255 {
        [px[0], px[1], px[2]]
    } else if a == 0 {
        [255, 255, 255]
    } else {
        let inv = 255 - a;
        [
            ((px[0] as u32 * a + 255 * inv + 127) / 255) as u8,
            ((px[1] as u32 * a + 255 * inv + 127) / 255) as u8,
            ((px[2] as u32 * a + 255 * inv + 127) / 255) as u8,
        ]
    }
}

#[inline]
fn luma(rgb: [u8; 3]) -> u8 {
    ((77u32 * rgb[0] as u32 + 150u32 * rgb[1] as u32 + 29u32 * rgb[2] as u32 + 128) >> 8) as u8
}

/// Estimates whether the image pair sits on a light background (e.g. white PDF/schematic)
/// or a dark background (e.g. dark-mode PCB/UI screenshot) by sampling border pixels.
fn estimate_is_light_background(img: &RgbaImage) -> bool {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return true;
    }
    let step_x = (w / 16).max(1);
    let step_y = (h / 16).max(1);
    let mut sum = 0u64;
    let mut count = 0u64;
    for x in (0..w).step_by(step_x as usize) {
        sum += luma(flatten_rgb(&img.get_pixel(x, 0).0)) as u64;
        sum += luma(flatten_rgb(&img.get_pixel(x, h - 1).0)) as u64;
        count += 2;
    }
    for y in (0..h).step_by(step_y as usize) {
        sum += luma(flatten_rgb(&img.get_pixel(0, y).0)) as u64;
        sum += luma(flatten_rgb(&img.get_pixel(w - 1, y).0)) as u64;
        count += 2;
    }
    sum.checked_div(count).is_none_or(|avg| avg >= 128)
}

/// Maps normalized heat intensity `t` in `[0.0, 1.0]` to a vivid thermal colormap
/// (deep blue -> cyan -> yellow -> orange -> red).
fn heatmap_color(t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    const STOPS: [(f32, [f32; 3]); 5] = [
        (0.00, [37.0, 99.0, 235.0]),  // Royal Blue
        (0.28, [6.0, 182.0, 212.0]),  // Cyan
        (0.55, [250.0, 204.0, 21.0]), // Yellow
        (0.78, [249.0, 115.0, 22.0]), // Orange
        (1.00, [239.0, 68.0, 68.0]),  // Vivid Red
    ];
    for w in STOPS.windows(2) {
        let (t0, c0) = w[0];
        let (t1, c1) = w[1];
        if t <= t1 {
            let f = ((t - t0) / (t1 - t0).max(1e-5)).clamp(0.0, 1.0);
            return [
                (c0[0] + (c1[0] - c0[0]) * f).round() as u8,
                (c0[1] + (c1[1] - c0[1]) * f).round() as u8,
                (c0[2] + (c1[2] - c0[2]) * f).round() as u8,
            ];
        }
    }
    [239, 68, 68]
}

/// Computes full visual diff analysis between `img_a` and `img_b` (with B shifted by `(dx, dy)`
/// pixels relative to A) at difference threshold `threshold` (0..=255).
pub fn compute_diff(
    img_a: &RgbaImage,
    img_b: &RgbaImage,
    dx: i32,
    dy: i32,
    threshold: u8,
) -> DiffAnalysis {
    let (wa, ha) = img_a.dimensions();
    let (wb, hb) = img_b.dimensions();
    let canvas_w = wa.max(wb).max(1);
    let canvas_h = ha.max(hb).max(1);

    let is_light_bg = estimate_is_light_background(img_a);
    let oob_fill: [u8; 3] = if is_light_bg {
        [255, 255, 255]
    } else {
        [18, 20, 26]
    };

    let raw_a = img_a.as_raw();
    let raw_b = img_b.as_raw();
    let stride_a = wa as usize * 4;
    let stride_b = wb as usize * 4;

    let total_pixels = (canvas_w as u64) * (canvas_h as u64);
    let mut rb_buf = vec![0u8; (canvas_w as usize) * (canvas_h as usize) * 4];
    let mut hm_buf = vec![0u8; (canvas_w as usize) * (canvas_h as usize) * 4];

    // Adaptive clustering grid cell size so even 4000x3000 300-DPI sheets cluster in <3ms
    let max_dim = canvas_w.max(canvas_h);
    let cell_size: u32 = if max_dim <= 640 {
        2
    } else if max_dim <= 1600 {
        4
    } else if max_dim <= 3200 {
        8
    } else {
        12
    };
    let grid_w = canvas_w.div_ceil(cell_size) as usize;
    let grid_h = canvas_h.div_ceil(cell_size) as usize;
    let mut grid_counts = vec![0u32; grid_w * grid_h];

    let mut diff_pixels: u64 = 0;
    let thresh_u8 = threshold;
    let denom = (255u32.saturating_sub(thresh_u8 as u32)).max(1) as f32;

    for y in 0..canvas_h {
        let in_a_y = y < ha;
        let by_i = (y as i32) - dy;
        let in_b_y = by_i >= 0 && (by_i as u32) < hb;
        let row_a_off = if in_a_y { (y as usize) * stride_a } else { 0 };
        let row_b_off = if in_b_y { (by_i as usize) * stride_b } else { 0 };
        let gy = (y / cell_size) as usize;
        let row_out_off = (y as usize) * (canvas_w as usize) * 4;

        for x in 0..canvas_w {
            let in_a = in_a_y && x < wa;
            let bx_i = (x as i32) - dx;
            let in_b = in_b_y && bx_i >= 0 && (bx_i as u32) < wb;

            let rgb_a = if in_a {
                let i = row_a_off + (x as usize) * 4;
                flatten_rgb(&raw_a[i..i + 4])
            } else {
                oob_fill
            };
            let rgb_b = if in_b {
                let i = row_b_off + (bx_i as usize) * 4;
                flatten_rgb(&raw_b[i..i + 4])
            } else {
                oob_fill
            };

            let dr = rgb_a[0].abs_diff(rgb_b[0]);
            let dg = rgb_a[1].abs_diff(rgb_b[1]);
            let db = rgb_a[2].abs_diff(rgb_b[2]);
            let max_d = dr.max(dg).max(db);
            let out_i = row_out_off + (x as usize) * 4;

            if max_d <= thresh_u8 {
                // Matched pixel: calm neutral grayscale so diffs stand out clearly
                let la = luma(rgb_a) as u32;
                let lb = luma(rgb_b) as u32;
                let avg = ((la + lb) / 2) as u8;
                let muted = if is_light_bg {
                    // Gently lift dark lines toward neutral slate-gray (95..255)
                    ((avg as u32 * 165 + 255 * 90) / 255) as u8
                } else {
                    // Gently dim bright lines toward calm dark neutral (16..165)
                    ((avg as u32 * 150 + 24 * 105) / 255) as u8
                };
                rb_buf[out_i] = muted;
                rb_buf[out_i + 1] = muted;
                rb_buf[out_i + 2] = muted;
                rb_buf[out_i + 3] = 255;

                // Heatmap matched backdrop: dark dimmed grayscale for contrast
                let hm_bg = ((avg as u32 * 64 + 18 * 191) / 255) as u8;
                hm_buf[out_i] = hm_bg;
                hm_buf[out_i + 1] = hm_bg;
                hm_buf[out_i + 2] = hm_bg;
                hm_buf[out_i + 3] = 255;
            } else {
                diff_pixels += 1;
                let gx = (x / cell_size) as usize;
                grid_counts[gy * grid_w + gx] += 1;

                // Red/Blue (Cyan = A only, Red = B only)
                let la = luma(rgb_a) as i32;
                let lb = luma(rgb_b) as i32;
                let strength = ((max_d as f32) / 255.0).clamp(0.35, 1.0);

                let a_dominant = if in_a && !in_b {
                    true
                } else if !in_a && in_b {
                    false
                } else if (la - lb).abs() >= 6 {
                    if is_light_bg { la < lb } else { la > lb }
                } else {
                    // Hue-only diff at similar luminance: split deterministically so it never vanishes
                    (rgb_a[1] as i32 + rgb_a[2] as i32) >= (rgb_b[1] as i32 + rgb_b[2] as i32)
                };

                let (rr, rg, rb) = if a_dominant {
                    // Vivid Cyan (#00B8D4 -> #00E5FF)
                    let base = if is_light_bg { 240.0 } else { 28.0 };
                    let r = base * (1.0 - strength) + 0.0 * strength;
                    let g = base * (1.0 - strength) + 198.0 * strength;
                    let b = base * (1.0 - strength) + 232.0 * strength;
                    (r as u8, g as u8, b as u8)
                } else {
                    // Vivid Red (#EE2E48 -> #FF3B30)
                    let base = if is_light_bg { 240.0 } else { 28.0 };
                    let r = base * (1.0 - strength) + 238.0 * strength;
                    let g = base * (1.0 - strength) + 46.0 * strength;
                    let b = base * (1.0 - strength) + 64.0 * strength;
                    (r as u8, g as u8, b as u8)
                };
                rb_buf[out_i] = rr;
                rb_buf[out_i + 1] = rg;
                rb_buf[out_i + 2] = rb;
                rb_buf[out_i + 3] = 255;

                // Heatmap color
                let norm = ((max_d.saturating_sub(thresh_u8)) as f32 / denom).clamp(0.08, 1.0);
                let hc = heatmap_color(norm);
                hm_buf[out_i] = hc[0];
                hm_buf[out_i + 1] = hc[1];
                hm_buf[out_i + 2] = hc[2];
                hm_buf[out_i + 3] = 255;
            }
        }
    }

    let regions = cluster_diff_grid(&grid_counts, grid_w, grid_h, cell_size, canvas_w, canvas_h);
    let diff_percent = if total_pixels == 0 {
        0.0
    } else {
        (diff_pixels as f64 * 100.0 / total_pixels as f64) as f32
    };

    DiffAnalysis {
        canvas_w,
        canvas_h,
        red_blue: RgbaImage::from_raw(canvas_w, canvas_h, rb_buf).expect("valid red_blue"),
        heatmap: RgbaImage::from_raw(canvas_w, canvas_h, hm_buf).expect("valid heatmap"),
        diff_pixels,
        diff_percent,
        regions,
    }
}

/// Clusters active cells in the downsampled diff grid using 1-cell morphological dilation
/// + 8-connected BFS, then merges nearly-touching boxes and sorts in reading order.
fn cluster_diff_grid(
    grid_counts: &[u32],
    grid_w: usize,
    grid_h: usize,
    cell_size: u32,
    canvas_w: u32,
    canvas_h: u32,
) -> Vec<DiffRect> {
    if grid_w == 0 || grid_h == 0 {
        return Vec::new();
    }

    // Dilate active cells by 1 cell radius to bridge tiny gaps inside characters/traces
    let mut dilated = vec![false; grid_w * grid_h];
    for gy in 0..grid_h {
        for gx in 0..grid_w {
            if grid_counts[gy * grid_w + gx] > 0 {
                let y0 = gy.saturating_sub(1);
                let y1 = (gy + 1).min(grid_h - 1);
                let x0 = gx.saturating_sub(1);
                let x1 = (gx + 1).min(grid_w - 1);
                for ny in y0..=y1 {
                    for nx in x0..=x1 {
                        dilated[ny * grid_w + nx] = true;
                    }
                }
            }
        }
    }

    let mut visited = vec![false; grid_w * grid_h];
    let mut queue = VecDeque::new();
    let mut rects: Vec<DiffRect> = Vec::new();

    for sy in 0..grid_h {
        for sx in 0..grid_w {
            let start = sy * grid_w + sx;
            if !dilated[start] || visited[start] {
                continue;
            }
            visited[start] = true;
            queue.push_back((sx, sy));

            let mut min_x = usize::MAX;
            let mut min_y = usize::MAX;
            let mut max_x = 0usize;
            let mut max_y = 0usize;
            let mut total_diff = 0usize;

            while let Some((cx, cy)) = queue.pop_front() {
                let cnt = grid_counts[cy * grid_w + cx] as usize;
                if cnt > 0 {
                    min_x = min_x.min(cx);
                    min_y = min_y.min(cy);
                    max_x = max_x.max(cx);
                    max_y = max_y.max(cy);
                    total_diff += cnt;
                }
                let y0 = cy.saturating_sub(1);
                let y1 = (cy + 1).min(grid_h - 1);
                let x0 = cx.saturating_sub(1);
                let x1 = (cx + 1).min(grid_w - 1);
                for ny in y0..=y1 {
                    for nx in x0..=x1 {
                        let idx = ny * grid_w + nx;
                        if dilated[idx] && !visited[idx] {
                            visited[idx] = true;
                            queue.push_back((nx, ny));
                        }
                    }
                }
            }

            if total_diff > 0 && min_x <= max_x && min_y <= max_y {
                let pad = (cell_size * 2).max(4);
                let x0 = (min_x as u32 * cell_size).saturating_sub(pad);
                let y0 = (min_y as u32 * cell_size).saturating_sub(pad);
                let x1 = ((max_x as u32 + 1) * cell_size + pad).min(canvas_w);
                let y1 = ((max_y as u32 + 1) * cell_size + pad).min(canvas_h);
                rects.push(DiffRect {
                    x: x0,
                    y: y0,
                    w: x1.saturating_sub(x0).max(1),
                    h: y1.saturating_sub(y0).max(1),
                    diff_pixels: total_diff,
                });
            }
        }
    }

    // Merge overlapping bounding boxes cleanly
    merge_overlapping_rects(&mut rects);

    // Sort in intuitive reading order (top-to-bottom bands, then left-to-right)
    let band = (canvas_h / 24).max(16);
    rects.sort_by_key(|r| (r.y / band, r.x, r.y));
    rects
}

fn merge_overlapping_rects(rects: &mut Vec<DiffRect>) {
    let mut changed = true;
    while changed {
        changed = false;
        let mut i = 0;
        while i < rects.len() {
            let mut j = i + 1;
            while j < rects.len() {
                if rects_overlap(rects[i], rects[j]) {
                    let a = rects[i];
                    let b = rects.remove(j);
                    let x0 = a.x.min(b.x);
                    let y0 = a.y.min(b.y);
                    let x1 = a.right().max(b.right());
                    let y1 = a.bottom().max(b.bottom());
                    rects[i] = DiffRect {
                        x: x0,
                        y: y0,
                        w: x1 - x0,
                        h: y1 - y0,
                        diff_pixels: a.diff_pixels + b.diff_pixels,
                    };
                    changed = true;
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
    }
}

fn rects_overlap(a: DiffRect, b: DiffRect) -> bool {
    a.x <= b.right() && b.x <= a.right() && a.y <= b.bottom() && b.y <= a.bottom()
}

/// Navigates circularly across detected diff regions (`delta = +1` for Next, `-1` for Prev).
pub fn step_region_index(current: Option<usize>, count: usize, delta: isize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let idx = match current {
        None => {
            if delta >= 0 {
                0
            } else {
                count - 1
            }
        }
        Some(cur) => {
            let c = count as isize;
            (((cur as isize + delta) % c) + c) as usize % count
        }
    };
    Some(idx)
}

/// Renders an exportable full-resolution `RgbaImage` matching the active view mode,
/// B-offset, swipe split ratio, blink phase, and optional diff bounding boxes.
#[allow(clippy::too_many_arguments)]
pub fn render_export_image(
    img_a: &RgbaImage,
    img_b: &RgbaImage,
    analysis: &DiffAnalysis,
    mode: DiffMode,
    dx: i32,
    dy: i32,
    split_ratio: f32,
    blink_show_b: bool,
    show_boxes: bool,
    active_region: Option<usize>,
) -> RgbaImage {
    let cw = analysis.canvas_w;
    let ch = analysis.canvas_h;

    let bg_fill = if estimate_is_light_background(img_a) {
        Rgba([255, 255, 255, 255])
    } else {
        Rgba([18, 20, 26, 255])
    };

    let mut out = match mode {
        DiffMode::RedBlue => analysis.red_blue.clone(),
        DiffMode::Heatmap => analysis.heatmap.clone(),
        DiffMode::Blink => {
            if blink_show_b {
                compose_shifted(img_b, cw, ch, dx, dy, bg_fill)
            } else {
                compose_shifted(img_a, cw, ch, 0, 0, bg_fill)
            }
        }
        DiffMode::Swipe => {
            let a_full = compose_shifted(img_a, cw, ch, 0, 0, bg_fill);
            let b_full = compose_shifted(img_b, cw, ch, dx, dy, bg_fill);
            let split_x = ((cw as f32) * split_ratio.clamp(0.0, 1.0)).round() as u32;
            let mut merged = a_full;
            for y in 0..ch {
                for x in split_x..cw {
                    merged.put_pixel(x, y, *b_full.get_pixel(x, y));
                }
                if split_x > 0 && split_x < cw {
                    merged.put_pixel(split_x, y, Rgba([255, 255, 255, 255]));
                    if split_x + 1 < cw {
                        merged.put_pixel(split_x + 1, y, Rgba([15, 23, 42, 255]));
                    }
                }
            }
            merged
        }
        DiffMode::SideBySide => {
            let gap = 4u32;
            let a_full = compose_shifted(img_a, cw, ch, 0, 0, bg_fill);
            let b_full = compose_shifted(img_b, cw, ch, dx, dy, bg_fill);
            let mut wide = RgbaImage::from_pixel(cw * 2 + gap, ch, Rgba([30, 41, 59, 255]));
            for y in 0..ch {
                for x in 0..cw {
                    wide.put_pixel(x, y, *a_full.get_pixel(x, y));
                    wide.put_pixel(cw + gap + x, y, *b_full.get_pixel(x, y));
                }
            }
            if show_boxes {
                draw_boxes_on_image(&mut wide, &analysis.regions, active_region, 0);
                draw_boxes_on_image(&mut wide, &analysis.regions, active_region, cw + gap);
            }
            return wide;
        }
    };

    if show_boxes {
        draw_boxes_on_image(&mut out, &analysis.regions, active_region, 0);
    }
    out
}

fn compose_shifted(
    src: &RgbaImage,
    cw: u32,
    ch: u32,
    dx: i32,
    dy: i32,
    bg_fill: Rgba<u8>,
) -> RgbaImage {
    let mut dst = RgbaImage::from_pixel(cw, ch, bg_fill);
    let (sw, sh) = src.dimensions();
    for y in 0..ch {
        let sy = y as i32 - dy;
        if sy < 0 || sy as u32 >= sh {
            continue;
        }
        for x in 0..cw {
            let sx = x as i32 - dx;
            if sx < 0 || sx as u32 >= sw {
                continue;
            }
            dst.put_pixel(x, y, *src.get_pixel(sx as u32, sy as u32));
        }
    }
    dst
}

fn draw_boxes_on_image(
    img: &mut RgbaImage,
    regions: &[DiffRect],
    active: Option<usize>,
    x_offset: u32,
) {
    let (iw, ih) = img.dimensions();
    for (idx, r) in regions.iter().enumerate() {
        let is_active = active == Some(idx);
        let color = if is_active {
            Rgba([250, 204, 21, 255]) // Bright amber-gold
        } else {
            Rgba([245, 158, 11, 230]) // Warm amber
        };
        let thickness = if is_active { 3u32 } else { 2u32 };
        let x0 = r.x.saturating_add(x_offset);
        let y0 = r.y;
        let x1 = r.right().saturating_add(x_offset).min(iw.saturating_sub(1));
        let y1 = r.bottom().min(ih.saturating_sub(1));
        if x0 >= iw || y0 >= ih || x1 <= x0 || y1 <= y0 {
            continue;
        }
        for t in 0..thickness {
            let tx0 = (x0 + t).min(x1);
            let tx1 = x1.saturating_sub(t).max(x0);
            let ty0 = (y0 + t).min(y1);
            let ty1 = y1.saturating_sub(t).max(y0);
            for x in x0..=x1 {
                img.put_pixel(x, ty0, color);
                img.put_pixel(x, ty1, color);
            }
            for y in y0..=y1 {
                img.put_pixel(tx0, y, color);
                img.put_pixel(tx1, y, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn white_canvas(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255]))
    }

    fn fill_rect(img: &mut RgbaImage, x0: u32, y0: u32, w: u32, h: u32, color: Rgba<u8>) {
        for y in y0..(y0 + h).min(img.height()) {
            for x in x0..(x0 + w).min(img.width()) {
                img.put_pixel(x, y, color);
            }
        }
    }

    #[test]
    fn identical_images_produce_zero_diff_and_neutral_gray() {
        let mut a = white_canvas(80, 60);
        fill_rect(&mut a, 10, 10, 20, 20, Rgba([0, 0, 0, 255]));
        let b = a.clone();

        let res = compute_diff(&a, &b, 0, 0, 16);
        assert_eq!(res.diff_pixels, 0);
        assert_eq!(res.diff_percent, 0.0);
        assert!(res.regions.is_empty());

        // Matched black line rendered as neutral gray (R == G == B)
        let p = res.red_blue.get_pixel(15, 15).0;
        assert_eq!(p[0], p[1]);
        assert_eq!(p[1], p[2]);
    }

    #[test]
    fn red_blue_distinguishes_a_only_cyan_and_b_only_red() {
        let mut a = white_canvas(100, 100);
        let mut b = white_canvas(100, 100);
        // Common mark
        fill_rect(&mut a, 10, 10, 10, 10, Rgba([20, 20, 20, 255]));
        fill_rect(&mut b, 10, 10, 10, 10, Rgba([20, 20, 20, 255]));
        // A-only mark -> Cyan
        fill_rect(&mut a, 20, 60, 12, 12, Rgba([10, 10, 10, 255]));
        // B-only mark -> Red
        fill_rect(&mut b, 65, 60, 12, 12, Rgba([10, 10, 10, 255]));

        let res = compute_diff(&a, &b, 0, 0, 16);
        assert_eq!(res.diff_pixels, 12 * 12 * 2);
        assert!((res.diff_percent - 2.88).abs() < 0.05);

        let cyan_px = res.red_blue.get_pixel(25, 65).0;
        assert!(cyan_px[2] > cyan_px[0] + 100, "A-only must be cyan, got {cyan_px:?}");
        assert!(cyan_px[1] > cyan_px[0] + 100, "A-only must be cyan, got {cyan_px:?}");

        let red_px = res.red_blue.get_pixel(70, 65).0;
        assert!(red_px[0] > red_px[2] + 100, "B-only must be red, got {red_px:?}");
        assert!(red_px[0] > red_px[1] + 100, "B-only must be red, got {red_px:?}");

        // Heatmap hot pixel must be high-intensity warm color
        let heat_px = res.heatmap.get_pixel(70, 65).0;
        assert!(heat_px[0] > 200, "Strong diff must be hot red on heatmap, got {heat_px:?}");
    }

    #[test]
    fn offset_compensation_aligns_shifted_image_b() {
        let mut a = white_canvas(100, 100);
        let mut b = white_canvas(100, 100);
        // Feature at (30, 30) in A, shifted by (-3, +4) to (27, 34) in B
        fill_rect(&mut a, 30, 30, 20, 20, Rgba([0, 0, 0, 255]));
        fill_rect(&mut b, 27, 34, 20, 20, Rgba([0, 0, 0, 255]));

        let unaligned = compute_diff(&a, &b, 0, 0, 16);
        assert!(unaligned.diff_pixels > 100);

        // Apply dx = +3, dy = -4 to shift B right by 3 and up by 4 -> exact alignment!
        let aligned = compute_diff(&a, &b, 3, -4, 16);
        assert_eq!(aligned.diff_pixels, 0, "aligned white-paper drawing should have 0 diff pixels");
        let center_px = aligned.red_blue.get_pixel(35, 35).0;
        assert_eq!(center_px[0], center_px[1]);
        assert_eq!(center_px[1], center_px[2]);
    }

    #[test]
    fn connected_component_clustering_and_jump_navigation() {
        let a = white_canvas(200, 200);
        let mut b = white_canvas(200, 200);
        // Two well-separated diff blobs
        fill_rect(&mut b, 20, 20, 16, 16, Rgba([0, 0, 0, 255]));
        fill_rect(&mut b, 140, 130, 20, 18, Rgba([0, 0, 0, 255]));

        let res = compute_diff(&a, &b, 0, 0, 16);
        assert_eq!(res.regions.len(), 2, "expected 2 clustered regions, got {:?}", res.regions);
        assert!(res.regions[0].y < res.regions[1].y);

        // Jump navigation wrap-around
        assert_eq!(step_region_index(None, 2, 1), Some(0));
        assert_eq!(step_region_index(Some(0), 2, 1), Some(1));
        assert_eq!(step_region_index(Some(1), 2, 1), Some(0));
        assert_eq!(step_region_index(Some(0), 2, -1), Some(1));
        assert_eq!(step_region_index(None, 0, 1), None);
    }

    #[test]
    fn threshold_filters_small_noise() {
        let a = RgbaImage::from_pixel(40, 40, Rgba([200, 200, 200, 255]));
        let b = RgbaImage::from_pixel(40, 40, Rgba([210, 210, 210, 255]));

        assert_eq!(compute_diff(&a, &b, 0, 0, 5).diff_pixels, 1600);
        assert_eq!(compute_diff(&a, &b, 0, 0, 16).diff_pixels, 0);
    }

    #[test]
    fn render_export_image_covers_all_modes_and_boxes() {
        let a = white_canvas(60, 40);
        let mut b = white_canvas(60, 40);
        fill_rect(&mut b, 20, 10, 10, 10, Rgba([0, 0, 0, 255]));
        let analysis = compute_diff(&a, &b, 0, 0, 16);

        for mode in DiffMode::ALL {
            let exported = render_export_image(&a, &b, &analysis, mode, 0, 0, 0.5, true, true, Some(0));
            if mode == DiffMode::SideBySide {
                assert_eq!(exported.width(), 60 * 2 + 4);
            } else {
                assert_eq!(exported.width(), 60);
            }
            assert_eq!(exported.height(), 40);
        }
    }
}
