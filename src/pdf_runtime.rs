use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use flate2::read::ZlibDecoder;
use image::RgbaImage;
use pdfium_render::prelude::*;
use sha2::{Digest, Sha256};

static PDFIUM_DLL_ZLIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pdfium.dll.zlib"));
static EXTRACTED_DLL_PATH: OnceLock<Result<PathBuf, String>> = OnceLock::new();

/// Extracts embedded compressed `pdfium.dll` to `%TEMP%\KasaneDiff\<hash>\pdfium.dll`.
pub fn ensure_pdfium_dll() -> Result<PathBuf, String> {
    EXTRACTED_DLL_PATH.get_or_init(extract_dll_inner).clone()
}

fn extract_dll_inner() -> Result<PathBuf, String> {
    let mut hasher = Sha256::new();
    hasher.update(PDFIUM_DLL_ZLIB);
    let digest = hasher.finalize();
    let hash_prefix: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();

    let dir = std::env::temp_dir().join("KasaneDiff").join(hash_prefix);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create PDFium temp dir: {e}"))?;

    let dll_path = dir.join("pdfium.dll");
    let marker_path = dir.join("pdfium.ready");

    if dll_path.exists() && marker_path.exists() {
        return Ok(dll_path);
    }

    let tmp_path = dir.join(format!("pdfium.{}.tmp", std::process::id()));
    {
        let mut decoder = ZlibDecoder::new(BufReader::new(PDFIUM_DLL_ZLIB));
        let mut out = File::create(&tmp_path)
            .map_err(|e| format!("Failed to create temporary pdfium.dll: {e}"))?;
        let mut buf = [0u8; 65536];
        loop {
            let n = decoder
                .read(&mut buf)
                .map_err(|e| format!("Failed to decompress pdfium.dll: {e}"))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("Failed to write pdfium.dll: {e}"))?;
        }
        out.flush()
            .map_err(|e| format!("Failed to flush pdfium.dll: {e}"))?;
    }

    if !dll_path.exists() {
        if let Err(err) = fs::rename(&tmp_path, &dll_path) {
            if !dll_path.exists() {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!("Failed to place pdfium.dll: {err}"));
            }
            let _ = fs::remove_file(&tmp_path);
        }
    } else {
        let _ = fs::remove_file(&tmp_path);
    }

    let _ = fs::write(&marker_path, b"ok");
    Ok(dll_path)
}

/// Initializes PDFium from the embedded DLL.
pub fn init_pdfium() -> Result<Pdfium, String> {
    let dll_path = ensure_pdfium_dll()?;
    match Pdfium::bind_to_library(&dll_path) {
        Ok(bindings) => Ok(Pdfium::new(bindings)),
        Err(PdfiumError::PdfiumLibraryBindingsAlreadyInitialized) => Ok(Pdfium::default()),
        Err(err) => Err(format!("Failed to initialize PDFium: {err}")),
    }
}

/// Renders a 0-based page from a PDF file at `dpi` (e.g. 150 / 200 / 300) into an `RgbaImage`
/// and returns `(rgba_image, total_page_count)`.
pub fn render_pdf_page_rgba(
    path: &Path,
    page_index: usize,
    dpi: u32,
) -> Result<(RgbaImage, usize), String> {
    let pdfium = init_pdfium()?;
    let bytes = fs::read(path).map_err(|e| format!("Failed to read PDF '{}': {e}", path.display()))?;
    let doc = pdfium
        .load_pdf_from_byte_slice(&bytes, None)
        .map_err(|e| format!("Failed to open PDF '{}': {e}", path.display()))?;

    let page_count = doc.pages().len() as usize;
    if page_count == 0 {
        return Err(format!("PDF '{}' has no pages.", path.display()));
    }
    let clamped_idx = page_index.min(page_count - 1);
    let page = doc
        .pages()
        .get(clamped_idx as i32)
        .map_err(|e| format!("Failed to access PDF page {}: {e}", clamped_idx + 1))?;

    let scale = (dpi.clamp(72, 400) as f32) / 72.0;
    let w_pt = page.width().value.max(1.0);
    let h_pt = page.height().value.max(1.0);
    // Cap maximum dimension to 6000px to prevent runaway RAM usage on huge architectural plots
    let max_dim = 6000.0f32;
    let raw_w = w_pt * scale;
    let raw_h = h_pt * scale;
    let fit_scale = if raw_w.max(raw_h) > max_dim {
        max_dim / raw_w.max(raw_h)
    } else {
        1.0
    };
    let target_w = ((raw_w * fit_scale).round() as i32).max(16);
    let target_h = ((raw_h * fit_scale).round() as i32).max(16);

    let config = PdfRenderConfig::new()
        .set_target_width(target_w)
        .set_target_height(target_h)
        .set_format(PdfBitmapFormat::BGRA)
        .set_reverse_byte_order(false)
        .clear_before_rendering(true)
        .set_clear_color(PdfColor::WHITE);

    let bitmap = page
        .render_with_config(&config)
        .map_err(|e| format!("Failed to render PDF page {}: {e}", clamped_idx + 1))?;

    let width = bitmap.width() as usize;
    let height = bitmap.height() as usize;
    let raw = bitmap.as_raw_bytes();
    let rgba = bgra_stride_to_rgba(&raw, width, height)?;
    let img = RgbaImage::from_raw(width as u32, height as u32, rgba)
        .ok_or_else(|| "PDFium returned mismatched bitmap dimensions.".to_string())?;
    Ok((img, page_count))
}

fn bgra_stride_to_rgba(raw: &[u8], width: usize, height: usize) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("PDFium rendered an empty bitmap.".into());
    }
    let row_bytes = width * 4;
    let stride = raw.len() / height;
    if stride < row_bytes {
        return Err("PDFium bitmap stride smaller than row width.".into());
    }
    let mut out = Vec::with_capacity(row_bytes * height);
    for y in 0..height {
        let row = &raw[y * stride..y * stride + row_bytes];
        for px in row.as_chunks::<4>().0 {
            // BGRA -> RGBA
            out.push(px[2]);
            out.push(px[1]);
            out.push(px[0]);
            out.push(px[3]);
        }
    }
    Ok(out)
}

/// Synchronized page controller for comparing two multi-page PDFs (or PDF + image)
/// with individual A/B page offset adjustments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PdfPageSync {
    pub base_page: usize,
    pub offset_a: isize,
    pub offset_b: isize,
}

impl PdfPageSync {
    pub fn reset(&mut self) {
        self.base_page = 0;
        self.offset_a = 0;
        self.offset_b = 0;
    }

    pub fn effective_page_a(&self, pages_a: usize) -> usize {
        if pages_a <= 1 {
            return 0;
        }
        let raw = (self.base_page as isize) + self.offset_a;
        raw.clamp(0, (pages_a - 1) as isize) as usize
    }

    pub fn effective_page_b(&self, pages_b: usize) -> usize {
        if pages_b <= 1 {
            return 0;
        }
        let raw = (self.base_page as isize) + self.offset_b;
        raw.clamp(0, (pages_b - 1) as isize) as usize
    }

    pub fn max_pages(pages_a: usize, pages_b: usize) -> usize {
        pages_a.max(pages_b).max(1)
    }

    pub fn step_sync(&mut self, delta: isize, pages_a: usize, pages_b: usize) -> bool {
        let max_idx = Self::max_pages(pages_a, pages_b).saturating_sub(1) as isize;
        let next = ((self.base_page as isize) + delta).clamp(0, max_idx) as usize;
        if next == self.base_page {
            return false;
        }
        self.base_page = next;
        true
    }

    pub fn adjust_offset_a(&mut self, delta: isize, pages_a: usize) -> bool {
        if pages_a <= 1 {
            return false;
        }
        let max_off = (pages_a - 1) as isize;
        let current_eff = self.effective_page_a(pages_a) as isize;
        let desired_eff = (current_eff + delta).clamp(0, max_off);
        let new_offset = desired_eff - (self.base_page as isize);
        if new_offset == self.offset_a {
            return false;
        }
        self.offset_a = new_offset;
        true
    }

    pub fn adjust_offset_b(&mut self, delta: isize, pages_b: usize) -> bool {
        if pages_b <= 1 {
            return false;
        }
        let max_off = (pages_b - 1) as isize;
        let current_eff = self.effective_page_b(pages_b) as isize;
        let desired_eff = (current_eff + delta).clamp(0, max_off);
        let new_offset = desired_eff - (self.base_page as isize);
        if new_offset == self.offset_b {
            return false;
        }
        self.offset_b = new_offset;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_page_sync_steps_and_offsets_clamp_safely() {
        let mut sync = PdfPageSync::default();
        assert_eq!(sync.effective_page_a(5), 0);
        assert_eq!(sync.effective_page_b(3), 0);

        // Step forward together
        assert!(sync.step_sync(1, 5, 3));
        assert_eq!(sync.effective_page_a(5), 1);
        assert_eq!(sync.effective_page_b(3), 1);

        // Offset B by +1 (e.g., cover page inserted in B)
        assert!(sync.adjust_offset_b(1, 3));
        assert_eq!(sync.effective_page_a(5), 1);
        assert_eq!(sync.effective_page_b(3), 2);

        // Stepping past B's max clamps B at page 2 while A continues to 2, 3, 4
        assert!(sync.step_sync(2, 5, 3));
        assert_eq!(sync.effective_page_a(5), 3);
        assert_eq!(sync.effective_page_b(3), 2);

        // Stepping before 0 clamps safely
        assert!(sync.step_sync(-10, 5, 3));
        assert_eq!(sync.base_page, 0);
        assert_eq!(sync.effective_page_a(5), 0);
        assert_eq!(sync.effective_page_b(3), 1);

        // Offset A backward at page 0 stays at 0
        assert!(!sync.adjust_offset_a(-1, 5));
        assert!(sync.adjust_offset_a(2, 5));
        assert_eq!(sync.effective_page_a(5), 2);
    }

    #[test]
    fn bgra_stride_to_rgba_converts_channel_order_with_padding() {
        // 2x1 image with 4 bytes of trailing stride padding per row
        let raw = [
            10u8, 20, 30, 255, // px0: B=10, G=20, R=30, A=255
            40, 50, 60, 200, // px1: B=40, G=50, R=60, A=200
            99, 99, 99, 99, // padding
        ];
        let rgba = bgra_stride_to_rgba(&raw, 2, 1).unwrap();
        assert_eq!(rgba, vec![30, 20, 10, 255, 60, 50, 40, 200]);
    }

    fn build_two_page_pdf_bytes() -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets = vec![0usize];
        let mut push_obj = |body: &str| {
            offsets.push(buf.len());
            buf.extend_from_slice(body.as_bytes());
        };
        push_obj("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        push_obj("2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n");
        push_obj("3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 5 0 R >>\nendobj\n");
        push_obj("4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 6 0 R >>\nendobj\n");
        let s1 = "0 0 0 rg 10 10 50 50 re f\n";
        push_obj(&format!("5 0 obj\n<< /Length {} >>\nstream\n{s1}endstream\nendobj\n", s1.len()));
        let s2 = "1 0 0 rg 100 20 60 60 re f\n";
        push_obj(&format!("6 0 obj\n<< /Length {} >>\nstream\n{s2}endstream\nendobj\n", s2.len()));

        let xref_pos = buf.len();
        buf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes());
        for off in offsets.iter().skip(1) {
            buf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        buf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
                offsets.len()
            )
            .as_bytes(),
        );
        buf
    }

    #[test]
    fn embedded_pdfium_renders_multipage_pdf_accurately() {
        let path = std::env::temp_dir().join(format!(
            "kasanediff_test_multipage_{}.pdf",
            std::process::id()
        ));
        fs::write(&path, build_two_page_pdf_bytes()).unwrap();

        let (p0, count0) = render_pdf_page_rgba(&path, 0, 72).unwrap();
        let (p1, count1) = render_pdf_page_rgba(&path, 1, 72).unwrap();
        let _ = fs::remove_file(&path);

        assert_eq!(count0, 2);
        assert_eq!(count1, 2);
        assert_eq!(p0.dimensions(), (200, 100));
        assert_eq!(p1.dimensions(), (200, 100));
        // Page 1 has black square near bottom-left (PDF y=10..60 -> image y=40..90, x=10..60)
        let p0_ink = p0.get_pixel(30, 65).0;
        assert!(p0_ink[0] < 30 && p0_ink[1] < 30 && p0_ink[2] < 30, "expected black on page 1, got {p0_ink:?}");
        // Page 2 has vivid red square (PDF x=100..160, y=20..80 -> image y=20..80)
        let p1_red = p1.get_pixel(130, 50).0;
        assert!(p1_red[0] > 220 && p1_red[1] < 30 && p1_red[2] < 30, "expected red on page 2 (verifies BGRA->RGBA channel order!), got {p1_red:?}");
    }
}
