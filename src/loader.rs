use std::path::{Path, PathBuf};

use image::RgbaImage;

use crate::pdf_runtime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotId {
    A,
    B,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteAction {
    SetA,
    SetB,
    ShiftBToAAndSetB,
}

/// Determines which slot receives a pasted image/file:
/// - Explicit slot overrides automatic routing.
/// - Otherwise: empty A -> A, A occupied & B empty -> B, both occupied -> shift B -> A and put new in B.
pub fn next_paste_action(has_a: bool, has_b: bool, explicit_slot: Option<SlotId>) -> PasteAction {
    match explicit_slot {
        Some(SlotId::A) => PasteAction::SetA,
        Some(SlotId::B) => PasteAction::SetB,
        None => {
            if !has_a {
                PasteAction::SetA
            } else if !has_b {
                PasteAction::SetB
            } else {
                PasteAction::ShiftBToAAndSetB
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocKind {
    Image,
    Pdf {
        page_count: usize,
        rendered_page: usize,
        rendered_dpi: u32,
    },
}

#[derive(Debug, Clone)]
pub struct LoadedDoc {
    pub path: PathBuf,
    pub display_name: String,
    pub kind: DocKind,
    pub rgba: RgbaImage,
}

impl LoadedDoc {
    pub fn from_clipboard_image(display_name: impl Into<String>, rgba: RgbaImage) -> Self {
        Self {
            path: PathBuf::from("clipboard.png"),
            display_name: display_name.into(),
            kind: DocKind::Image,
            rgba,
        }
    }
    pub fn is_pdf(&self) -> bool {
        matches!(self.kind, DocKind::Pdf { .. })
    }

    pub fn page_count(&self) -> usize {
        match self.kind {
            DocKind::Image => 1,
            DocKind::Pdf { page_count, .. } => page_count,
        }
    }

    pub fn current_page_zero_based(&self) -> usize {
        match self.kind {
            DocKind::Image => 0,
            DocKind::Pdf { rendered_page, .. } => rendered_page,
        }
    }

    pub fn dimensions(&self) -> (u32, u32) {
        self.rgba.dimensions()
    }
}

pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "pdf",
];

pub fn is_supported_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| {
            let lower = ext.to_ascii_lowercase();
            SUPPORTED_EXTENSIONS.contains(&lower.as_str())
        })
        .unwrap_or(false)
}

pub fn is_pdf_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

pub fn display_file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| path.display().to_string())
}

/// Loads either an image file (PNG/JPEG/WebP/BMP/TIFF) or a specific 0-based page of a PDF file.
pub fn load_document(path: &Path, page_index: usize, pdf_dpi: u32) -> Result<LoadedDoc, String> {
    if !path.is_file() {
        return Err(format!("File not found: {}", path.display()));
    }
    let name = display_file_name(path);
    if is_pdf_path(path) {
        let (rgba, page_count) = pdf_runtime::render_pdf_page_rgba(path, page_index, pdf_dpi)?;
        let clamped = page_index.min(page_count.saturating_sub(1));
        Ok(LoadedDoc {
            path: path.to_path_buf(),
            display_name: name,
            kind: DocKind::Pdf {
                page_count,
                rendered_page: clamped,
                rendered_dpi: pdf_dpi,
            },
            rgba,
        })
    } else {
        let dyn_img = image::open(path)
            .map_err(|e| format!("Failed to open image '{}': {e}", path.display()))?;
        Ok(LoadedDoc {
            path: path.to_path_buf(),
            display_name: name,
            kind: DocKind::Image,
            rgba: dyn_img.to_rgba8(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_extensions_match_spec() {
        for ext in ["png", "PNG", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "pdf", "PDF"] {
            let p = PathBuf::from(format!("sample.{ext}"));
            assert!(is_supported_path(&p), "expected {ext} to be supported");
        }
        assert!(!is_supported_path(Path::new("notes.txt")));
        assert!(!is_supported_path(Path::new("board.dxf")));
        assert!(is_pdf_path(Path::new("spec_revB.PDF")));
        assert!(!is_pdf_path(Path::new("board.png")));
    }

    #[test]
    fn paste_action_state_machine_handles_auto_and_explicit_slots() {
        // Auto routing: empty -> A -> B -> Shift(B->A, new->B)
        assert_eq!(next_paste_action(false, false, None), PasteAction::SetA);
        assert_eq!(next_paste_action(true, false, None), PasteAction::SetB);
        assert_eq!(
            next_paste_action(true, true, None),
            PasteAction::ShiftBToAAndSetB
        );
        // Only B filled, A empty -> fills A
        assert_eq!(next_paste_action(false, true, None), PasteAction::SetA);

        // Explicit slot always targets that slot
        assert_eq!(
            next_paste_action(true, true, Some(SlotId::A)),
            PasteAction::SetA
        );
        assert_eq!(
            next_paste_action(false, false, Some(SlotId::B)),
            PasteAction::SetB
        );
    }
}
