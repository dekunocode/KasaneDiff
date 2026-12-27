use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const DEFAULT_WINDOW_WIDTH: f32 = 1240.0;
pub const DEFAULT_WINDOW_HEIGHT: f32 = 760.0;
pub const MIN_WINDOW_WIDTH: f32 = 920.0;
pub const MIN_WINDOW_HEIGHT: f32 = 580.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Auto,
    Ja,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OverlayPalette {
    #[default]
    RedCyan,
    MagentaCyan,
    OrangeBlue,
}

impl OverlayPalette {
    pub const ALL: [Self; 3] = [Self::RedCyan, Self::MagentaCyan, Self::OrangeBlue];

    /// Returns `(a_only_rgb, b_only_rgb)` as RGB byte triples.
    pub fn diff_rgb(self) -> ([u8; 3], [u8; 3]) {
        match self {
            Self::RedCyan => ([0, 198, 232], [238, 46, 64]),
            Self::MagentaCyan => ([0, 200, 235], [224, 36, 176]),
            Self::OrangeBlue => ([0, 114, 230], [235, 110, 0]),
        }
    }

    /// Returns `(a_swatch_hex, b_swatch_hex)` for compact UI color chips.
    pub fn swatch_hex(self) -> (u32, u32) {
        match self {
            Self::RedCyan => (0x00c6e8, 0xee2e40),
            Self::MagentaCyan => (0x00c8eb, 0xe024b0),
            Self::OrangeBlue => (0x0072e6, 0xeb6e00),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LoupeMode {
    #[default]
    Overlay,
    ImageB,
    ImageA,
}

impl LoupeMode {
    pub fn next(self) -> Self {
        match self {
            Self::Overlay => Self::ImageB,
            Self::ImageB => Self::ImageA,
            Self::ImageA => Self::Overlay,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredWindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub language: Language,
    pub theme: ThemeMode,
    pub pdf_dpi: u32,
    pub diff_threshold: u8,
    pub show_boxes: bool,
    pub match_fade: u8,
    pub overlay_palette: OverlayPalette,
    pub show_checklist: bool,
    pub show_minimap: bool,
    pub loupe_mode: LoupeMode,
    pub auto_check_updates: bool,
    pub last_update_check_epoch: u64,
    pub window_bounds: Option<StoredWindowBounds>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: Language::Auto,
            theme: ThemeMode::Dark,
            pdf_dpi: 200,
            diff_threshold: 16,
            show_boxes: true,
            match_fade: 65,
            overlay_palette: OverlayPalette::RedCyan,
            show_checklist: true,
            show_minimap: true,
            loupe_mode: LoupeMode::Overlay,
            auto_check_updates: true,
            last_update_check_epoch: 0,
            window_bounds: None,
        }
    }
}

impl AppSettings {
    pub fn sanitized(mut self) -> Self {
        self.pdf_dpi = match self.pdf_dpi {
            150 | 200 | 300 => self.pdf_dpi,
            d if d < 175 => 150,
            d if d < 250 => 200,
            _ => 300,
        };
        self.diff_threshold = self.diff_threshold.clamp(1, 100);
        self.match_fade = self.match_fade.min(100);
        self
    }
}

pub fn settings_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA")
        && !appdata.trim().is_empty()
    {
        return PathBuf::from(appdata).join("KasaneDiff");
    }
    std::env::temp_dir().join("KasaneDiff")
}

pub fn settings_file_path() -> PathBuf {
    settings_dir().join("settings.json")
}

pub fn load_settings() -> AppSettings {
    load_settings_from(&settings_file_path())
}

pub fn load_settings_from(path: &Path) -> AppSettings {
    let Ok(raw) = fs::read_to_string(path) else {
        return AppSettings::default();
    };
    let trimmed = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw);
    serde_json::from_str::<AppSettings>(trimmed)
        .unwrap_or_default()
        .sanitized()
}

pub fn save_settings(settings: &AppSettings) {
    let _ = save_settings_to(&settings_file_path(), settings);
}

pub fn save_settings_to(path: &Path, settings: &AppSettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create settings dir failed: {e}"))?;
    }
    let clean = settings.clone().sanitized();
    let json = serde_json::to_string_pretty(&clean)
        .map_err(|e| format!("serialize settings failed: {e}"))?;
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    fs::write(&tmp, json).map_err(|e| format!("write temp settings failed: {e}"))?;
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("commit settings failed: {err} / {e}")
        })?;
    }
    Ok(())
}

/// Validates saved window bounds against available monitor rects `(x, y, w, h)`.
pub fn resolve_window_bounds(
    saved: Option<StoredWindowBounds>,
    displays: &[(f32, f32, f32, f32)],
) -> Option<StoredWindowBounds> {
    let sb = saved?;
    if (sb.width as f32) < MIN_WINDOW_WIDTH || (sb.height as f32) < MIN_WINDOW_HEIGHT {
        return None;
    }
    if displays.is_empty() {
        return Some(sb);
    }
    let sx = sb.x as f32;
    let sy = sb.y as f32;
    let sw = sb.width as f32;
    let sh = sb.height as f32;

    let visible = displays.iter().any(|&(dx, dy, dw, dh)| {
        let ix0 = sx.max(dx);
        let iy0 = sy.max(dy);
        let ix1 = (sx + sw).min(dx + dw);
        let iy1 = (sy + sh).min(dy + dh);
        (ix1 - ix0) >= 120.0 && (iy1 - iy0) >= 80.0
    });
    visible.then_some(sb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_settings_path(label: &str) -> PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        let id = N.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!("kasanediff_settings_{label}_{}_{id}", std::process::id()))
            .join("settings.json")
    }

    #[test]
    fn settings_roundtrip_and_sanitization() {
        let path = temp_settings_path("roundtrip");
        let s = AppSettings {
            language: Language::En,
            theme: ThemeMode::Light,
            pdf_dpi: 280,
            diff_threshold: 250,
            show_boxes: false,
            match_fade: 140,
            overlay_palette: OverlayPalette::OrangeBlue,
            show_checklist: false,
            show_minimap: false,
            loupe_mode: LoupeMode::ImageB,
            auto_check_updates: false,
            last_update_check_epoch: 1_700_000_123,
            window_bounds: Some(StoredWindowBounds {
                x: 80,
                y: 40,
                width: 1300,
                height: 820,
                maximized: false,
            }),
        };
        save_settings_to(&path, &s).unwrap();
        let loaded = load_settings_from(&path);
        assert_eq!(loaded.language, Language::En);
        assert_eq!(loaded.theme, ThemeMode::Light);
        assert_eq!(loaded.pdf_dpi, 300);
        assert_eq!(loaded.diff_threshold, 100);
        assert!(!loaded.show_boxes);
        assert_eq!(loaded.match_fade, 100);
        assert_eq!(loaded.overlay_palette, OverlayPalette::OrangeBlue);
        assert!(!loaded.show_checklist);
        assert!(!loaded.show_minimap);
        assert_eq!(loaded.loupe_mode, LoupeMode::ImageB);
        assert!(!loaded.auto_check_updates);
        assert_eq!(loaded.last_update_check_epoch, 1_700_000_123);
        assert_eq!(loaded.window_bounds.unwrap().width, 1300);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn corrupt_or_missing_settings_falls_back_to_default() {
        let path = temp_settings_path("corrupt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{ not valid json").unwrap();
        let loaded = load_settings_from(&path);
        assert_eq!(loaded.pdf_dpi, 200);
        assert_eq!(loaded.diff_threshold, 16);
        assert!(loaded.show_boxes);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn resolve_window_bounds_rejects_offscreen_and_too_small() {
        let displays = [(0.0, 0.0, 1920.0, 1080.0)];
        let good = StoredWindowBounds {
            x: 100,
            y: 100,
            width: 1240,
            height: 760,
            maximized: false,
        };
        assert_eq!(resolve_window_bounds(Some(good), &displays), Some(good));

        let offscreen = StoredWindowBounds {
            x: 4000,
            y: 100,
            width: 1240,
            height: 760,
            maximized: false,
        };
        assert_eq!(resolve_window_bounds(Some(offscreen), &displays), None);

        let tiny = StoredWindowBounds {
            x: 100,
            y: 100,
            width: 400,
            height: 300,
            maximized: false,
        };
        assert_eq!(resolve_window_bounds(Some(tiny), &displays), None);
    }
}
