use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::diff_engine::{OverlayStyle, compute_diff};
use crate::loader::{is_supported_path, load_document};

const MAX_SCAN_DEPTH: usize = 8;
const MAX_FAST_BYTE_CMP_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderPairStatus {
    Pending,
    Different,
    Identical,
    OnlyInA,
    OnlyInB,
    Error,
}

#[derive(Debug, Clone)]
pub struct FolderPairEntry {
    /// Relative path from folder root (normalized with `/` separators).
    pub rel_path: String,
    pub path_a: Option<PathBuf>,
    pub path_b: Option<PathBuf>,
    pub status: FolderPairStatus,
    pub diff_percent: Option<f32>,
    pub diff_regions: usize,
    pub diff_pixels: u64,
    pub reviewed: bool,
    pub error_msg: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FolderDiffCounts {
    pub total: usize,
    pub different: usize,
    pub identical: usize,
    pub only_a: usize,
    pub only_b: usize,
    pub errors: usize,
    pub pending: usize,
    pub reviewed: usize,
}

#[derive(Debug, Clone)]
pub struct FolderCompareSession {
    pub dir_a: PathBuf,
    pub dir_b: PathBuf,
    pub entries: Vec<FolderPairEntry>,
    pub selected_index: Option<usize>,
    pub filter_diff_only: bool,
    pub scanning: bool,
    pub scanned_count: usize,
    pub total_to_scan: usize,
}

impl FolderCompareSession {
    pub fn new(dir_a: PathBuf, dir_b: PathBuf, entries: Vec<FolderPairEntry>) -> Self {
        let total_to_scan = entries
            .iter()
            .filter(|e| e.status == FolderPairStatus::Pending)
            .count();
        Self {
            dir_a,
            dir_b,
            entries,
            selected_index: None,
            filter_diff_only: false,
            scanning: total_to_scan > 0,
            scanned_count: 0,
            total_to_scan,
        }
    }

    pub fn counts(&self) -> FolderDiffCounts {
        let mut c = FolderDiffCounts {
            total: self.entries.len(),
            ..Default::default()
        };
        for e in &self.entries {
            match e.status {
                FolderPairStatus::Different => c.different += 1,
                FolderPairStatus::Identical => c.identical += 1,
                FolderPairStatus::OnlyInA => c.only_a += 1,
                FolderPairStatus::OnlyInB => c.only_b += 1,
                FolderPairStatus::Error => c.errors += 1,
                FolderPairStatus::Pending => c.pending += 1,
            }
            if e.reviewed {
                c.reviewed += 1;
            }
        }
        c
    }

    /// Returns indices into `self.entries` matching the active filter (`filter_diff_only`).
    pub fn filtered_indices(&self) -> Vec<usize> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                if self.filter_diff_only {
                    matches!(e.status, FolderPairStatus::Different | FolderPairStatus::Error)
                } else {
                    true
                }
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Circularly steps through the filtered list (`delta = +1` for Next, `-1` for Prev).
    pub fn step_filtered(&self, delta: isize) -> Option<usize> {
        let list = self.filtered_indices();
        if list.is_empty() {
            return None;
        }
        let pos = self
            .selected_index
            .and_then(|sel| list.iter().position(|&idx| idx == sel));
        let next_pos = match pos {
            None => {
                if delta >= 0 {
                    0
                } else {
                    list.len() - 1
                }
            }
            Some(p) => {
                let len = list.len() as isize;
                (((p as isize + delta) % len) + len) as usize % list.len()
            }
        };
        Some(list[next_pos])
    }

    /// Returns the best initial entry to auto-load once scanning finishes:
    /// prefers the first `Different` entry, falling back to the first entry overall.
    pub fn first_recommended_index(&self) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| e.status == FolderPairStatus::Different)
            .or_else(|| (!self.entries.is_empty()).then_some(0))
    }
}

#[derive(Debug, Clone)]
pub struct PairEvalUpdate {
    pub index: usize,
    pub status: FolderPairStatus,
    pub diff_percent: Option<f32>,
    pub diff_regions: usize,
    pub diff_pixels: u64,
    pub error_msg: Option<String>,
}

/// Recursively collects supported image/PDF files under `root`, keyed by lowercase
/// `/`-separated relative path for deterministic case-insensitive pairing on Windows.
fn collect_supported_files(root: &Path) -> Result<BTreeMap<String, (String, PathBuf)>, String> {
    if !root.is_dir() {
        return Err(format!("Folder not found: {}", root.display()));
    }
    let mut map = BTreeMap::new();
    collect_recursive(root, root, 0, &mut map)?;
    Ok(map)
}

fn collect_recursive(
    root: &Path,
    dir: &Path,
    depth: usize,
    out: &mut BTreeMap<String, (String, PathBuf)>,
) -> Result<(), String> {
    if depth > MAX_SCAN_DEPTH {
        return Ok(());
    }
    let read_dir = fs::read_dir(dir)
        .map_err(|e| format!("Failed to read folder '{}': {e}", dir.display()))?;

    for entry in read_dir.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            collect_recursive(root, &path, depth + 1, out)?;
        } else if ft.is_file() && is_supported_path(&path) {
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let rel_norm = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let key = rel_norm.to_lowercase();
            out.entry(key).or_insert((rel_norm, path));
        }
    }
    Ok(())
}

/// Scans `dir_a` and `dir_b` and pairs matching supported files by relative path.
/// Paired entries start with `FolderPairStatus::Pending` until evaluated.
pub fn pair_folders(dir_a: &Path, dir_b: &Path) -> Result<Vec<FolderPairEntry>, String> {
    let map_a = collect_supported_files(dir_a)?;
    let mut map_b = collect_supported_files(dir_b)?;

    let mut entries = Vec::with_capacity(map_a.len() + map_b.len());

    for (key, (rel_a, path_a)) in map_a {
        if let Some((_, path_b)) = map_b.remove(&key) {
            entries.push(FolderPairEntry {
                rel_path: rel_a,
                path_a: Some(path_a),
                path_b: Some(path_b),
                status: FolderPairStatus::Pending,
                diff_percent: None,
                diff_regions: 0,
                diff_pixels: 0,
                reviewed: false,
                error_msg: None,
            });
        } else {
            entries.push(FolderPairEntry {
                rel_path: rel_a,
                path_a: Some(path_a),
                path_b: None,
                status: FolderPairStatus::OnlyInA,
                diff_percent: None,
                diff_regions: 0,
                diff_pixels: 0,
                reviewed: false,
                error_msg: None,
            });
        }
    }

    for (_, (rel_b, path_b)) in map_b {
        entries.push(FolderPairEntry {
            rel_path: rel_b,
            path_a: None,
            path_b: Some(path_b),
            status: FolderPairStatus::OnlyInB,
            diff_percent: None,
            diff_regions: 0,
            diff_pixels: 0,
            reviewed: false,
            error_msg: None,
        });
    }

    entries.sort_by_key(|a| a.rel_path.to_lowercase());
    Ok(entries)
}

fn files_byte_identical(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) else {
        return false;
    };
    if ma.len() != mb.len() || ma.len() > MAX_FAST_BYTE_CMP_BYTES {
        return false;
    }
    let (Ok(ba), Ok(bb)) = (fs::read(a), fs::read(b)) else {
        return false;
    };
    ba == bb
}

/// Evaluates a single paired `(path_a, path_b)` entry at the given threshold and PDF DPI.
pub fn evaluate_pair_entry(
    index: usize,
    path_a: &Path,
    path_b: &Path,
    threshold: u8,
    pdf_dpi: u32,
) -> PairEvalUpdate {
    if files_byte_identical(path_a, path_b) {
        return PairEvalUpdate {
            index,
            status: FolderPairStatus::Identical,
            diff_percent: Some(0.0),
            diff_regions: 0,
            diff_pixels: 0,
            error_msg: None,
        };
    }

    let doc_a = match load_document(path_a, 0, pdf_dpi) {
        Ok(d) => d,
        Err(err) => {
            return PairEvalUpdate {
                index,
                status: FolderPairStatus::Error,
                diff_percent: None,
                diff_regions: 0,
                diff_pixels: 0,
                error_msg: Some(err),
            };
        }
    };
    let doc_b = match load_document(path_b, 0, pdf_dpi) {
        Ok(d) => d,
        Err(err) => {
            return PairEvalUpdate {
                index,
                status: FolderPairStatus::Error,
                diff_percent: None,
                diff_regions: 0,
                diff_pixels: 0,
                error_msg: Some(err),
            };
        }
    };

    let analysis = compute_diff(
        &doc_a.rgba,
        &doc_b.rgba,
        0,
        0,
        threshold,
        OverlayStyle::default(),
    );

    if analysis.diff_pixels == 0 {
        PairEvalUpdate {
            index,
            status: FolderPairStatus::Identical,
            diff_percent: Some(0.0),
            diff_regions: 0,
            diff_pixels: 0,
            error_msg: None,
        }
    } else {
        PairEvalUpdate {
            index,
            status: FolderPairStatus::Different,
            diff_percent: Some(analysis.diff_percent),
            diff_regions: analysis.regions.len(),
            diff_pixels: analysis.diff_pixels,
            error_msg: None,
        }
    }
}

/// Evaluates all paired entries synchronously (convenient for unit tests & batch CLI).
#[cfg(test)]
pub fn compare_folders_sync(
    dir_a: &Path,
    dir_b: &Path,
    threshold: u8,
    pdf_dpi: u32,
) -> Result<FolderCompareSession, String> {
    let entries = pair_folders(dir_a, dir_b)?;
    let mut session = FolderCompareSession::new(dir_a.to_path_buf(), dir_b.to_path_buf(), entries);
    for idx in 0..session.entries.len() {
        if session.entries[idx].status == FolderPairStatus::Pending
            && let (Some(pa), Some(pb)) = (
                session.entries[idx].path_a.clone(),
                session.entries[idx].path_b.clone(),
            )
        {
            let upd = evaluate_pair_entry(idx, &pa, &pb, threshold, pdf_dpi);
            let e = &mut session.entries[idx];
            e.status = upd.status;
            e.diff_percent = upd.diff_percent;
            e.diff_regions = upd.diff_regions;
            e.diff_pixels = upd.diff_pixels;
            e.error_msg = upd.error_msg;
            session.scanned_count += 1;
        }
    }
    session.scanning = false;
    session.selected_index = session.first_recommended_index();
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn save_solid(path: &Path, w: u32, h: u32, color: Rgba<u8>) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let img = RgbaImage::from_pixel(w, h, color);
        img.save(path).unwrap();
    }

    #[test]
    fn pairs_folders_detects_diff_identical_only_a_only_b_and_filters() {
        let base = std::env::temp_dir().join(format!(
            "kasanediff_folder_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let dir_a = base.join("revA");
        let dir_b = base.join("revB");
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();

        // 1) Identical pair (nested subfolder + case-insensitive filename)
        save_solid(&dir_a.join("sub/same.png"), 32, 32, Rgba([240, 240, 240, 255]));
        save_solid(&dir_b.join("sub/SAME.PNG"), 32, 32, Rgba([240, 240, 240, 255]));

        // 2) Different pair
        save_solid(&dir_a.join("board.png"), 32, 32, Rgba([255, 255, 255, 255]));
        let mut changed = RgbaImage::from_pixel(32, 32, Rgba([255, 255, 255, 255]));
        for y in 8..16 {
            for x in 8..16 {
                changed.put_pixel(x, y, Rgba([20, 20, 20, 255]));
            }
        }
        changed.save(dir_b.join("board.png")).unwrap();

        // 3) Only in A
        save_solid(&dir_a.join("removed_sheet.png"), 16, 16, Rgba([200, 200, 200, 255]));

        // 4) Only in B
        save_solid(&dir_b.join("added_sheet.png"), 16, 16, Rgba([180, 180, 180, 255]));

        // 5) Unsupported file should be ignored
        fs::write(dir_a.join("readme.txt"), "ignore me").unwrap();
        fs::write(dir_b.join("readme.txt"), "ignore me too").unwrap();

        let mut session = compare_folders_sync(&dir_a, &dir_b, 16, 200).unwrap();
        let counts = session.counts();
        assert_eq!(counts.total, 4);
        assert_eq!(counts.different, 1);
        assert_eq!(counts.identical, 1);
        assert_eq!(counts.only_a, 1);
        assert_eq!(counts.only_b, 1);
        assert_eq!(counts.errors, 0);

        // Recommended initial selection points to the Different entry ("board.png")
        let sel = session.selected_index.unwrap();
        assert_eq!(session.entries[sel].rel_path, "board.png");
        assert_eq!(session.entries[sel].status, FolderPairStatus::Different);
        assert!(session.entries[sel].diff_percent.unwrap() > 1.0);
        assert!(session.entries[sel].diff_regions >= 1);

        // Filter "diff only" narrows to 1 item
        session.filter_diff_only = true;
        let filtered = session.filtered_indices();
        assert_eq!(filtered, vec![sel]);
        assert_eq!(session.step_filtered(1), Some(sel));

        // Unfiltered navigation cycles across all 4 items
        session.filter_diff_only = false;
        let next = session.step_filtered(1).unwrap();
        assert_ne!(next, sel);
        let prev = session.step_filtered(-1).unwrap();
        assert_ne!(prev, sel);

        let _ = fs::remove_dir_all(&base);
    }
}
