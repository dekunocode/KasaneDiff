use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    App, Context, CursorStyle, ExternalPaths, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Render, RenderImage, ScrollEvent, SharedString,
    Window, div, prelude::*, px, rgb, rgba,
};

use crate::diff_engine::{
    DiffAnalysis, DiffMode, compute_diff, render_export_image, rgba_to_render_image,
    step_region_index,
};
use crate::i18n::Texts;
use crate::loader::{LoadedDoc, SlotId, is_supported_path, load_document};
use crate::pdf_runtime::PdfPageSync;
use crate::settings::{AppSettings, StoredWindowBounds, ThemeMode, save_settings};
use crate::ui::compare_canvas::{
    CompareCanvasState, CompareDragKind, ComparePaintInput, render_compare_canvas,
};
use crate::ui::theme::{SimpleTooltip, Theme};
use crate::updater::{
    self, CURRENT_VERSION, CheckOutcome, UpdateInfo, UpdateProgress, VerifiedUpdate,
};
use crate::win32::{HwndHandle, copy_rgba_to_clipboard_cf_dib, extract_hwnd};

#[derive(Debug, Clone)]
enum UpdateUiState {
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Downloading {
        info: UpdateInfo,
        downloaded: u64,
        total: Option<u64>,
    },
    Verifying,
    Ready {
        version: String,
        verified: VerifiedUpdate,
    },
    Error(String),
}

pub struct KasaneDiffView {
    focus_handle: FocusHandle,
    main_hwnd: Option<HwndHandle>,
    settings: AppSettings,

    // Documents & rendered images
    doc_a: Option<Arc<LoadedDoc>>,
    doc_b: Option<Arc<LoadedDoc>>,
    render_a: Option<Arc<RenderImage>>,
    render_b: Option<Arc<RenderImage>>,
    pdf_sync: PdfPageSync,

    // Diff analysis & cached GPU textures
    analysis: Option<Arc<DiffAnalysis>>,
    render_red_blue: Option<Arc<RenderImage>>,
    render_heatmap: Option<Arc<RenderImage>>,
    mode: DiffMode,
    offset_b: (i32, i32),
    active_region: Option<usize>,

    // Blink state
    blink_auto: bool,
    blink_show_b: bool,
    blink_gen: u64,

    // Canvas pan/zoom/swipe state
    canvas: CompareCanvasState,

    // Async job generations & busy indicators
    load_gen_a: u64,
    load_gen_b: u64,
    diff_gen: u64,
    is_loading_a: bool,
    is_loading_b: bool,
    is_diffing: bool,
    is_drag_over: bool,
    is_dialog_open: bool,

    // Toast notification
    toast: Option<(String, bool)>,
    toast_gen: u64,

    // Self-updater
    update_available: Option<UpdateInfo>,
    update_modal_open: bool,
    update_state: UpdateUiState,
}

impl KasaneDiffView {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        settings: AppSettings,
        cli_paths: Vec<PathBuf>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let main_hwnd = extract_hwnd(window);

        let mut view = Self {
            focus_handle,
            main_hwnd,
            settings,
            doc_a: None,
            doc_b: None,
            render_a: None,
            render_b: None,
            pdf_sync: PdfPageSync::default(),
            analysis: None,
            render_red_blue: None,
            render_heatmap: None,
            mode: DiffMode::RedBlue,
            offset_b: (0, 0),
            active_region: None,
            blink_auto: true,
            blink_show_b: false,
            blink_gen: 0,
            canvas: CompareCanvasState::default(),
            load_gen_a: 0,
            load_gen_b: 0,
            diff_gen: 0,
            is_loading_a: false,
            is_loading_b: false,
            is_diffing: false,
            is_drag_over: false,
            is_dialog_open: false,
            toast: None,
            toast_gen: 0,
            update_available: None,
            update_modal_open: false,
            update_state: UpdateUiState::Idle,
        };

        // Load CLI paths if provided (kasanediff.exe a [b])
        let supported: Vec<PathBuf> = cli_paths
            .into_iter()
            .filter(|p| p.is_file() && is_supported_path(p))
            .collect();
        if !supported.is_empty() {
            view.load_paths_auto(supported, None, cx);
        }

        // Background 24h auto update check
        let now = updater::current_epoch_secs();
        if updater::should_auto_check(
            view.settings.auto_check_updates,
            view.settings.last_update_check_epoch,
            now,
        ) {
            view.start_update_check(false, cx);
        }

        view
    }

    pub fn loc(&self) -> Texts {
        Texts::new(self.settings.language)
    }

    fn theme(&self) -> Theme {
        Theme::from_mode(self.settings.theme)
    }

    fn has_both(&self) -> bool {
        self.doc_a.is_some() && self.doc_b.is_some()
    }

    fn has_any(&self) -> bool {
        self.doc_a.is_some() || self.doc_b.is_some()
    }

    fn has_pdf(&self) -> bool {
        self.doc_a.as_ref().is_some_and(|d| d.is_pdf())
            || self.doc_b.as_ref().is_some_and(|d| d.is_pdf())
    }

    fn is_modal_blocking(&self) -> bool {
        self.is_dialog_open || self.update_modal_open
    }

    fn is_busy(&self) -> bool {
        self.is_loading_a || self.is_loading_b || self.is_diffing
    }

    fn canvas_size(&self) -> (u32, u32) {
        if let Some(ref a) = self.analysis {
            return (a.canvas_w, a.canvas_h);
        }
        let sa = self.doc_a.as_ref().map(|d| d.dimensions()).unwrap_or((0, 0));
        let sb = self.doc_b.as_ref().map(|d| d.dimensions()).unwrap_or((0, 0));
        (sa.0.max(sb.0), sa.1.max(sb.1))
    }

    pub fn shutdown_and_save(&mut self, bounds: StoredWindowBounds) {
        self.settings.window_bounds = Some(bounds);
        save_settings(&self.settings);
    }

    fn show_toast(&mut self, msg: impl Into<String>, is_error: bool, cx: &mut Context<Self>) {
        self.toast = Some((msg.into(), is_error));
        self.toast_gen = self.toast_gen.wrapping_add(1);
        let expected = self.toast_gen;
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(3200))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.toast_gen == expected {
                    view.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // =========================================================================
    // Document Loading & PDF Page Synchronization
    // =========================================================================
    fn open_slot_dialog(&mut self, slot: SlotId, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        self.is_dialog_open = true;
        cx.notify();

        let loc = self.loc();
        let title = match slot {
            SlotId::A => loc.dialog_open_title_a(),
            SlotId::B => loc.dialog_open_title_b(),
        };
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title(title)
            .add_filter(
                "Images & PDF",
                &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "pdf"],
            )
            .add_filter("PDF", &["pdf"])
            .add_filter(
                "Images",
                &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff"],
            );
        if let Some(hwnd) = self.main_hwnd.as_ref() {
            dialog = dialog.set_parent(hwnd);
        }

        cx.spawn(async move |this, cx| {
            let picked = dialog.pick_file().await.map(|h| h.path().to_path_buf());
            let _ = this.update(cx, |view, cx| {
                view.is_dialog_open = false;
                if let Some(path) = picked {
                    view.load_single_slot(slot, path, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_paths_auto(
        &mut self,
        paths: Vec<PathBuf>,
        drop_is_right_half: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let valid: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| p.is_file() && is_supported_path(p))
            .collect();
        if valid.is_empty() {
            let msg = self.loc().pick(
                "非対応のファイル形式です（PNG / JPEG / WebP / BMP / TIFF / PDF に対応）",
                "Unsupported file format (PNG / JPEG / WebP / BMP / TIFF / PDF)",
            );
            self.show_toast(msg, true, cx);
            return;
        }

        if valid.len() >= 2 {
            self.pdf_sync.reset();
            self.offset_b = (0, 0);
            self.active_region = None;
            self.load_pair(valid[0].clone(), valid[1].clone(), cx);
        } else {
            let path = valid.into_iter().next().unwrap();
            let slot = if self.doc_a.is_none() {
                SlotId::A
            } else if self.doc_b.is_none() || drop_is_right_half == Some(true) {
                SlotId::B
            } else {
                SlotId::A
            };
            self.load_single_slot(slot, path, cx);
        }
    }

    fn load_single_slot(&mut self, slot: SlotId, path: PathBuf, cx: &mut Context<Self>) {
        let dpi = self.settings.pdf_dpi;
        let page_idx = match slot {
            SlotId::A => {
                self.pdf_sync.offset_a = 0;
                self.pdf_sync.base_page
            }
            SlotId::B => {
                self.pdf_sync.offset_b = 0;
                self.pdf_sync.base_page
            }
        };
        let expected_gen = match slot {
            SlotId::A => {
                self.load_gen_a = self.load_gen_a.wrapping_add(1);
                self.is_loading_a = true;
                self.load_gen_a
            }
            SlotId::B => {
                self.load_gen_b = self.load_gen_b.wrapping_add(1);
                self.is_loading_b = true;
                self.load_gen_b
            }
        };
        cx.notify();

        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let res = load_document(&path, page_idx, dpi);
            let _ = tx.send_blocking(res);
        });

        cx.spawn(async move |this, cx| {
            let Ok(res) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                let current_gen = match slot {
                    SlotId::A => view.load_gen_a,
                    SlotId::B => view.load_gen_b,
                };
                if current_gen != expected_gen {
                    return;
                }
                match slot {
                    SlotId::A => view.is_loading_a = false,
                    SlotId::B => view.is_loading_b = false,
                }
                match res {
                    Ok(doc) => {
                        let render_img = rgba_to_render_image(&doc.rgba);
                        let arc_doc = Arc::new(doc);
                        match slot {
                            SlotId::A => {
                                view.doc_a = Some(arc_doc);
                                view.render_a = Some(render_img);
                            }
                            SlotId::B => {
                                view.doc_b = Some(arc_doc);
                                view.render_b = Some(render_img);
                            }
                        }
                        view.offset_b = (0, 0);
                        view.active_region = None;
                        view.canvas.reset_fit();
                        view.schedule_diff_recompute(cx);
                        view.ensure_blink_loop(cx);
                    }
                    Err(err) => {
                        view.show_toast(err, true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_pair(&mut self, path_a: PathBuf, path_b: PathBuf, cx: &mut Context<Self>) {
        let dpi = self.settings.pdf_dpi;
        self.load_gen_a = self.load_gen_a.wrapping_add(1);
        self.load_gen_b = self.load_gen_b.wrapping_add(1);
        let exp_a = self.load_gen_a;
        let exp_b = self.load_gen_b;
        self.is_loading_a = true;
        self.is_loading_b = true;
        cx.notify();

        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let ra = load_document(&path_a, 0, dpi);
            let rb = load_document(&path_b, 0, dpi);
            let _ = tx.send_blocking((ra, rb));
        });

        cx.spawn(async move |this, cx| {
            let Ok((ra, rb)) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                let mut had_err = None;
                let mut updated = false;
                if view.load_gen_a == exp_a {
                    view.is_loading_a = false;
                    updated = true;
                    match ra {
                        Ok(doc) => {
                            view.render_a = Some(rgba_to_render_image(&doc.rgba));
                            view.doc_a = Some(Arc::new(doc));
                        }
                        Err(e) => had_err = Some(e),
                    }
                }
                if view.load_gen_b == exp_b {
                    view.is_loading_b = false;
                    updated = true;
                    match rb {
                        Ok(doc) => {
                            view.render_b = Some(rgba_to_render_image(&doc.rgba));
                            view.doc_b = Some(Arc::new(doc));
                        }
                        Err(e) => had_err = Some(e),
                    }
                }
                if let Some(err) = had_err {
                    view.show_toast(err, true, cx);
                }
                if updated {
                    view.offset_b = (0, 0);
                    view.active_region = None;
                    view.canvas.reset_fit();
                    view.schedule_diff_recompute(cx);
                    view.ensure_blink_loop(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reload_pdfs_for_sync(&mut self, cx: &mut Context<Self>) {
        let dpi = self.settings.pdf_dpi;
        let pages_a = self.doc_a.as_ref().map(|d| d.page_count()).unwrap_or(1);
        let pages_b = self.doc_b.as_ref().map(|d| d.page_count()).unwrap_or(1);
        let target_a = self.pdf_sync.effective_page_a(pages_a);
        let target_b = self.pdf_sync.effective_page_b(pages_b);

        let task_a = self.doc_a.as_ref().and_then(|d| {
            if d.is_pdf()
                && (d.current_page_zero_based() != target_a
                    || matches!(d.kind, crate::loader::DocKind::Pdf { rendered_dpi, .. } if rendered_dpi != dpi))
            {
                Some((d.path.clone(), target_a))
            } else {
                None
            }
        });
        let task_b = self.doc_b.as_ref().and_then(|d| {
            if d.is_pdf()
                && (d.current_page_zero_based() != target_b
                    || matches!(d.kind, crate::loader::DocKind::Pdf { rendered_dpi, .. } if rendered_dpi != dpi))
            {
                Some((d.path.clone(), target_b))
            } else {
                None
            }
        });

        if task_a.is_none() && task_b.is_none() {
            return;
        }

        let exp_a = if task_a.is_some() {
            self.load_gen_a = self.load_gen_a.wrapping_add(1);
            self.is_loading_a = true;
            Some(self.load_gen_a)
        } else {
            None
        };
        let exp_b = if task_b.is_some() {
            self.load_gen_b = self.load_gen_b.wrapping_add(1);
            self.is_loading_b = true;
            Some(self.load_gen_b)
        } else {
            None
        };
        cx.notify();

        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let ra = task_a.map(|(p, idx)| load_document(&p, idx, dpi));
            let rb = task_b.map(|(p, idx)| load_document(&p, idx, dpi));
            let _ = tx.send_blocking((ra, rb));
        });

        cx.spawn(async move |this, cx| {
            let Ok((ra, rb)) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                let mut updated = false;
                if let (Some(gen_a), Some(res)) = (exp_a, ra)
                    && view.load_gen_a == gen_a
                {
                    view.is_loading_a = false;
                    updated = true;
                    match res {
                        Ok(doc) => {
                            view.render_a = Some(rgba_to_render_image(&doc.rgba));
                            view.doc_a = Some(Arc::new(doc));
                        }
                        Err(e) => view.show_toast(e, true, cx),
                    }
                }
                if let (Some(gen_b), Some(res)) = (exp_b, rb)
                    && view.load_gen_b == gen_b
                {
                    view.is_loading_b = false;
                    updated = true;
                    match res {
                        Ok(doc) => {
                            view.render_b = Some(rgba_to_render_image(&doc.rgba));
                            view.doc_b = Some(Arc::new(doc));
                        }
                        Err(e) => view.show_toast(e, true, cx),
                    }
                }
                if updated {
                    view.active_region = None;
                    view.schedule_diff_recompute(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn step_pdf_sync(&mut self, delta: isize, cx: &mut Context<Self>) {
        if !self.has_pdf() {
            return;
        }
        let pa = self.doc_a.as_ref().map(|d| d.page_count()).unwrap_or(1);
        let pb = self.doc_b.as_ref().map(|d| d.page_count()).unwrap_or(1);
        if self.pdf_sync.step_sync(delta, pa, pb) {
            self.reload_pdfs_for_sync(cx);
        }
    }

    fn adjust_pdf_offset(&mut self, slot: SlotId, delta: isize, cx: &mut Context<Self>) {
        let changed = match slot {
            SlotId::A => {
                let pa = self.doc_a.as_ref().map(|d| d.page_count()).unwrap_or(1);
                self.pdf_sync.adjust_offset_a(delta, pa)
            }
            SlotId::B => {
                let pb = self.doc_b.as_ref().map(|d| d.page_count()).unwrap_or(1);
                self.pdf_sync.adjust_offset_b(delta, pb)
            }
        };
        if changed {
            self.reload_pdfs_for_sync(cx);
        }
    }

    fn set_pdf_dpi(&mut self, dpi: u32, cx: &mut Context<Self>) {
        if self.settings.pdf_dpi == dpi {
            return;
        }
        self.settings.pdf_dpi = dpi;
        save_settings(&self.settings);
        self.reload_pdfs_for_sync(cx);
        cx.notify();
    }

    fn swap_slots(&mut self, cx: &mut Context<Self>) {
        if !self.has_any() {
            return;
        }
        std::mem::swap(&mut self.doc_a, &mut self.doc_b);
        std::mem::swap(&mut self.render_a, &mut self.render_b);
        std::mem::swap(&mut self.pdf_sync.offset_a, &mut self.pdf_sync.offset_b);
        self.offset_b = (-self.offset_b.0, -self.offset_b.1);
        self.active_region = None;
        self.schedule_diff_recompute(cx);
        let msg = self.loc().toast_swapped().to_string();
        self.show_toast(msg, false, cx);
    }

    // =========================================================================
    // Diff Computation, Navigation, Offset, Blink
    // =========================================================================
    fn schedule_diff_recompute(&mut self, cx: &mut Context<Self>) {
        let (Some(doc_a), Some(doc_b)) = (self.doc_a.clone(), self.doc_b.clone()) else {
            self.analysis = None;
            self.render_red_blue = None;
            self.render_heatmap = None;
            self.active_region = None;
            cx.notify();
            return;
        };

        let (dx, dy) = self.offset_b;
        let threshold = self.settings.diff_threshold;
        self.diff_gen = self.diff_gen.wrapping_add(1);
        let expected_gen = self.diff_gen;
        self.is_diffing = true;
        cx.notify();

        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let analysis = compute_diff(&doc_a.rgba, &doc_b.rgba, dx, dy, threshold);
            let rb_tex = rgba_to_render_image(&analysis.red_blue);
            let hm_tex = rgba_to_render_image(&analysis.heatmap);
            let _ = tx.send_blocking((Arc::new(analysis), rb_tex, hm_tex));
        });

        cx.spawn(async move |this, cx| {
            let Ok((analysis, rb_tex, hm_tex)) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                if view.diff_gen != expected_gen {
                    return;
                }
                view.is_diffing = false;
                let region_count = analysis.regions.len();
                if let Some(cur) = view.active_region
                    && cur >= region_count
                {
                    view.active_region = None;
                }
                view.analysis = Some(analysis);
                view.render_red_blue = Some(rb_tex);
                view.render_heatmap = Some(hm_tex);
                cx.notify();
            });
        })
        .detach();
    }

    fn set_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.ensure_blink_loop(cx);
        cx.notify();
    }

    fn ensure_blink_loop(&mut self, cx: &mut Context<Self>) {
        self.blink_gen = self.blink_gen.wrapping_add(1);
        if self.mode != DiffMode::Blink || !self.blink_auto || !self.has_both() {
            return;
        }
        let expected = self.blink_gen;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let keep_going = this
                    .update(cx, |view, cx| {
                        if view.blink_gen != expected
                            || view.mode != DiffMode::Blink
                            || !view.blink_auto
                            || !view.has_both()
                        {
                            return false;
                        }
                        view.blink_show_b = !view.blink_show_b;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn manual_blink_toggle(&mut self, cx: &mut Context<Self>) {
        if !self.has_both() {
            return;
        }
        if self.mode != DiffMode::Blink {
            self.mode = DiffMode::Blink;
            self.blink_auto = false;
            self.blink_show_b = true;
            self.blink_gen = self.blink_gen.wrapping_add(1);
        } else {
            self.blink_auto = false;
            self.blink_gen = self.blink_gen.wrapping_add(1);
            self.blink_show_b = !self.blink_show_b;
        }
        cx.notify();
    }

    fn toggle_blink_auto(&mut self, cx: &mut Context<Self>) {
        self.blink_auto = !self.blink_auto;
        self.ensure_blink_loop(cx);
        cx.notify();
    }

    fn nudge_offset(&mut self, dx: i32, dy: i32, cx: &mut Context<Self>) {
        if !self.has_both() {
            return;
        }
        self.offset_b.0 = (self.offset_b.0 + dx).clamp(-2000, 2000);
        self.offset_b.1 = (self.offset_b.1 + dy).clamp(-2000, 2000);
        self.schedule_diff_recompute(cx);
    }

    fn reset_offset(&mut self, cx: &mut Context<Self>) {
        if self.offset_b == (0, 0) {
            return;
        }
        self.offset_b = (0, 0);
        self.schedule_diff_recompute(cx);
        let msg = self.loc().toast_offset_reset().to_string();
        self.show_toast(msg, false, cx);
    }

    fn adjust_threshold(&mut self, delta: i32, cx: &mut Context<Self>) {
        let next = (self.settings.diff_threshold as i32 + delta).clamp(1, 100) as u8;
        if next == self.settings.diff_threshold {
            return;
        }
        self.settings.diff_threshold = next;
        save_settings(&self.settings);
        self.schedule_diff_recompute(cx);
        cx.notify();
    }

    fn toggle_boxes(&mut self, cx: &mut Context<Self>) {
        self.settings.show_boxes = !self.settings.show_boxes;
        save_settings(&self.settings);
        cx.notify();
    }

    fn jump_diff_region(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(ref analysis) = self.analysis else {
            return;
        };
        if analysis.regions.is_empty() {
            let msg = self.loc().toast_no_diffs().to_string();
            self.show_toast(msg, false, cx);
            return;
        }
        let next = step_region_index(self.active_region, analysis.regions.len(), delta);
        self.active_region = next;
        if let Some(idx) = next {
            let rect = analysis.regions[idx];
            let csize = (analysis.canvas_w, analysis.canvas_h);
            self.canvas.jump_to_rect(rect, csize, self.mode);
            if !self.settings.show_boxes {
                self.settings.show_boxes = true;
            }
        }
        cx.notify();
    }

    // =========================================================================
    // Export PNG & Clipboard CF_DIB
    // =========================================================================
    fn build_current_export(&self) -> Option<image::RgbaImage> {
        let (Some(doc_a), Some(doc_b), Some(analysis)) =
            (&self.doc_a, &self.doc_b, &self.analysis)
        else {
            return None;
        };
        Some(render_export_image(
            &doc_a.rgba,
            &doc_b.rgba,
            analysis,
            self.mode,
            self.offset_b.0,
            self.offset_b.1,
            self.canvas.split_ratio,
            self.blink_show_b,
            self.settings.show_boxes,
            self.active_region,
        ))
    }

    fn copy_diff_to_clipboard(&mut self, cx: &mut Context<Self>) {
        let Some(img) = self.build_current_export() else {
            return;
        };
        match copy_rgba_to_clipboard_cf_dib(&img) {
            Ok(()) => {
                let msg = self.loc().toast_copied().to_string();
                self.show_toast(msg, false, cx);
            }
            Err(err) => {
                self.show_toast(err, true, cx);
            }
        }
    }

    fn save_diff_png_dialog(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() || !self.has_both() {
            return;
        }
        let Some(img) = self.build_current_export() else {
            return;
        };

        self.is_dialog_open = true;
        cx.notify();

        let loc = self.loc();
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title(loc.dialog_save_png_title())
            .set_file_name("kasanediff_result.png")
            .add_filter("PNG Image", &["png"]);
        if let Some(hwnd) = self.main_hwnd.as_ref() {
            dialog = dialog.set_parent(hwnd);
        }

        cx.spawn(async move |this, cx| {
            let target = dialog.save_file().await.map(|h| h.path().to_path_buf());
            let save_res = if let Some(path) = target {
                let (tx, rx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    let res = img
                        .save(&path)
                        .map(|()| path)
                        .map_err(|e| format!("Failed to save PNG: {e}"));
                    let _ = tx.send_blocking(res);
                });
                rx.recv().await.ok()
            } else {
                None
            };

            let _ = this.update(cx, |view, cx| {
                view.is_dialog_open = false;
                if let Some(res) = save_res {
                    match res {
                        Ok(saved_path) => {
                            let name = saved_path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("kasanediff_result.png");
                            let msg = format!("{}{name}", view.loc().toast_saved_prefix());
                            view.show_toast(msg, false, cx);
                        }
                        Err(err) => view.show_toast(err, true, cx),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // =========================================================================
    // Theme & Language & Updater
    // =========================================================================
    fn toggle_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.loc().lang.toggled_setting();
        self.settings.language = next;
        save_settings(&self.settings);
        window.set_window_title(self.loc().window_title());
        cx.notify();
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.settings.theme = match self.settings.theme {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        };
        save_settings(&self.settings);
        cx.notify();
    }

    fn open_update_modal(&mut self, cx: &mut Context<Self>) {
        if self.is_dialog_open {
            return;
        }
        self.update_modal_open = true;
        if let Some(info) = self.update_available.clone() {
            if matches!(self.update_state, UpdateUiState::Idle | UpdateUiState::UpToDate) {
                self.update_state = UpdateUiState::Available(info);
            }
            cx.notify();
        } else if !matches!(
            self.update_state,
            UpdateUiState::Checking
                | UpdateUiState::Downloading { .. }
                | UpdateUiState::Verifying
                | UpdateUiState::Ready { .. }
        ) {
            self.start_update_check(true, cx);
        } else {
            cx.notify();
        }
    }

    fn start_update_check(&mut self, user_initiated: bool, cx: &mut Context<Self>) {
        if user_initiated {
            self.update_state = UpdateUiState::Checking;
            cx.notify();
        }
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let res = updater::check_latest_release();
            let _ = tx.send_blocking(res);
        });

        cx.spawn(async move |this, cx| {
            let Ok(res) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                view.settings.last_update_check_epoch = updater::current_epoch_secs();
                save_settings(&view.settings);
                match res {
                    Ok(CheckOutcome::UpToDate) => {
                        view.update_available = None;
                        if user_initiated {
                            view.update_state = UpdateUiState::UpToDate;
                        }
                    }
                    Ok(CheckOutcome::UpdateAvailable(info)) => {
                        view.update_available = Some(info.clone());
                        if user_initiated || view.update_modal_open {
                            view.update_state = UpdateUiState::Available(info);
                        }
                    }
                    Err(err) => {
                        if user_initiated {
                            view.update_state = UpdateUiState::Error(err);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_update_download(&mut self, info: UpdateInfo, cx: &mut Context<Self>) {
        self.update_state = UpdateUiState::Downloading {
            info: info.clone(),
            downloaded: 0,
            total: info.asset_size,
        };
        cx.notify();

        let (tx, rx) = async_channel::unbounded();
        let info_for_worker = info.clone();
        std::thread::spawn(move || {
            let res = updater::download_and_verify_update(&info_for_worker, |p| {
                let _ = tx.send_blocking(p);
            });
            match res {
                Ok(verified) => {
                    let _ = tx.send_blocking(UpdateProgress::Ready(verified));
                }
                Err(err) => {
                    let _ = tx.send_blocking(UpdateProgress::Failed(err));
                }
            }
        });

        cx.spawn(async move |this, cx| {
            while let Ok(progress) = rx.recv().await {
                let done = this
                    .update(cx, |view, cx| {
                        match progress {
                            UpdateProgress::Downloading { downloaded, total } => {
                                view.update_state = UpdateUiState::Downloading {
                                    info: info.clone(),
                                    downloaded,
                                    total,
                                };
                                cx.notify();
                                false
                            }
                            UpdateProgress::Verifying => {
                                view.update_state = UpdateUiState::Verifying;
                                cx.notify();
                                false
                            }
                            UpdateProgress::Ready(verified) => {
                                view.update_state = UpdateUiState::Ready {
                                    version: info.version.clone(),
                                    verified,
                                };
                                cx.notify();
                                true
                            }
                            UpdateProgress::Failed(err) => {
                                view.update_state = UpdateUiState::Error(err);
                                cx.notify();
                                true
                            }
                        }
                    })
                    .unwrap_or(true);
                if done {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_verified_update(&mut self, verified: VerifiedUpdate, cx: &mut Context<Self>) {
        match updater::swap_executable(&verified.exe_path, &verified.part_path, &verified.old_path)
        {
            Ok(()) => {
                if let Err(err) = updater::launch_updated_executable(&verified.exe_path) {
                    self.update_state = UpdateUiState::Error(err);
                    cx.notify();
                } else {
                    cx.quit();
                }
            }
            Err(err) => {
                self.update_state = UpdateUiState::Error(err);
                cx.notify();
            }
        }
    }

    // =========================================================================
    // Mouse & Keyboard Event Handlers
    // =========================================================================
    fn on_canvas_mouse_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        if self.is_modal_blocking() || !self.has_any() {
            return;
        }
        if ev.click_count >= 2 {
            self.canvas.reset_fit();
            cx.notify();
            return;
        }
        if self.mode == DiffMode::Swipe && self.canvas.is_near_divider(ev.position.x) {
            self.canvas.drag_kind = CompareDragKind::Divider;
            self.canvas.update_split_from_x(ev.position.x);
        } else {
            self.canvas.drag_kind = CompareDragKind::Pan;
            self.canvas.last_mouse = Some(ev.position);
        }
        cx.notify();
    }

    fn on_root_mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_drag_over {
            self.is_drag_over = false;
            cx.notify();
        }
        if self.is_modal_blocking() {
            return;
        }
        match self.canvas.drag_kind {
            CompareDragKind::Divider => {
                self.canvas.update_split_from_x(ev.position.x);
                cx.notify();
            }
            CompareDragKind::Pan => {
                if let Some(prev) = self.canvas.last_mouse {
                    let dx = f32::from(ev.position.x) - f32::from(prev.x);
                    let dy = f32::from(ev.position.y) - f32::from(prev.y);
                    self.canvas.pan_x += dx;
                    self.canvas.pan_y += dy;
                    self.canvas.last_mouse = Some(ev.position);
                    cx.notify();
                }
            }
            CompareDragKind::None => {
                if self.mode == DiffMode::SideBySide && self.has_both() {
                    let prev = self.canvas.hover_img_pos;
                    self.canvas
                        .update_hover_pos(ev.position, self.canvas_size(), self.mode);
                    if self.canvas.hover_img_pos != prev {
                        cx.notify();
                    }
                }
            }
        }
    }

    fn on_root_mouse_up(
        &mut self,
        _ev: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.canvas.drag_kind != CompareDragKind::None {
            self.canvas.drag_kind = CompareDragKind::None;
            self.canvas.last_mouse = None;
            cx.notify();
        }
    }

    fn on_canvas_wheel(
        &mut self,
        ev: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_modal_blocking() || !self.has_any() {
            return;
        }
        self.canvas
            .handle_wheel(ev.delta, ev.position, self.canvas_size(), self.mode);
        cx.notify();
    }

    fn on_root_key_down(
        &mut self,
        ev: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;

        if key.eq_ignore_ascii_case("escape") {
            if self.update_modal_open
                && !matches!(
                    self.update_state,
                    UpdateUiState::Downloading { .. } | UpdateUiState::Verifying
                )
            {
                self.update_modal_open = false;
                cx.notify();
            }
            return;
        }

        if self.is_modal_blocking() {
            return;
        }

        if mods.control {
            match key {
                "s" | "S" => self.save_diff_png_dialog(cx),
                "c" | "C" => self.copy_diff_to_clipboard(cx),
                "1" => {
                    self.canvas.set_zoom(1.0);
                    cx.notify();
                }
                "0" => {
                    self.canvas.reset_fit();
                    cx.notify();
                }
                _ => {}
            }
            return;
        }

        if mods.alt || mods.platform {
            return;
        }

        let step = if mods.shift { 10 } else { 1 };
        match key {
            "1" => self.set_mode(DiffMode::RedBlue, cx),
            "2" => self.set_mode(DiffMode::Swipe, cx),
            "3" => self.set_mode(DiffMode::SideBySide, cx),
            "4" => self.set_mode(DiffMode::Blink, cx),
            "5" => self.set_mode(DiffMode::Heatmap, cx),
            "up" => self.nudge_offset(0, -step, cx),
            "down" => self.nudge_offset(0, step, cx),
            "left" => self.nudge_offset(-step, 0, cx),
            "right" => self.nudge_offset(step, 0, cx),
            "0" => self.reset_offset(cx),
            "n" | "N" => self.jump_diff_region(1, cx),
            "p" | "P" => self.jump_diff_region(-1, cx),
            "b" | "B" => self.toggle_boxes(cx),
            "space" => self.manual_blink_toggle(cx),
            "f" | "F" => {
                self.canvas.reset_fit();
                cx.notify();
            }
            "s" | "S" => self.swap_slots(cx),
            "pageup" => self.step_pdf_sync(-1, cx),
            "pagedown" => self.step_pdf_sync(1, cx),
            "+" | "=" => {
                self.canvas.step_zoom(1.25, self.canvas_size(), self.mode);
                cx.notify();
            }
            "-" => {
                self.canvas.step_zoom(0.8, self.canvas_size(), self.mode);
                cx.notify();
            }
            _ => {}
        }
    }

    // =========================================================================
    // UI Rendering Helpers
    // =========================================================================
    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let loc = self.loc();
        let has_both = self.has_both();

        let label_a = self
            .doc_a
            .as_ref()
            .map(|d| format!("A: {}", truncate_chars(&d.display_name, 13)))
            .unwrap_or_else(|| loc.open_a().to_string());
        let label_b = self
            .doc_b
            .as_ref()
            .map(|d| format!("B: {}", truncate_chars(&d.display_name, 13)))
            .unwrap_or_else(|| loc.open_b().to_string());

        let swap_tip: SharedString = loc.swap_tip().into();
        let export_tip: SharedString = loc.export_png_tip().into();
        let copy_tip: SharedString = loc.copy_img_tip().into();
        let lang_tip: SharedString = loc.lang_tip().into();
        let theme_tip: SharedString = if t.is_dark {
            loc.theme_tip_to_light().into()
        } else {
            loc.theme_tip_to_dark().into()
        };
        let has_update = self.update_available.is_some();
        let update_tip: SharedString = if has_update {
            loc.update_tip_available().into()
        } else {
            loc.update_tip().into()
        };

        let mode_items: [(DiffMode, &str, &str); 5] = [
            (DiffMode::RedBlue, "mode-redblue", loc.mode_red_blue()),
            (DiffMode::Swipe, "mode-swipe", loc.mode_swipe()),
            (DiffMode::SideBySide, "mode-side", loc.mode_side_by_side()),
            (DiffMode::Blink, "mode-blink", loc.mode_blink()),
            (DiffMode::Heatmap, "mode-heat", loc.mode_heatmap()),
        ];

        div()
            .w_full()
            .h(px(42.0))
            .px(px(10.0))
            .bg(t.bg_toolbar)
            .border_b_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            // Left: File A / Swap / File B
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("btn-open-a")
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .bg(t.bg_control)
                            .border_1()
                            .border_color(if self.doc_a.is_some() { t.slot_a } else { t.border })
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.bg_control_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_slot_dialog(SlotId::A, cx);
                            }))
                            .child(div().w(px(7.0)).h(px(7.0)).rounded(px(4.0)).bg(t.slot_a))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.text_primary)
                                    .child(label_a),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-swap")
                            .w(px(26.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(t.bg_control)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.bg_control_hover).border_color(t.accent))
                            .tooltip(move |_, cx| SimpleTooltip::build(swap_tip.clone(), t, cx))
                            .on_click(cx.listener(|this, _, _, cx| this.swap_slots(cx)))
                            .child(div().text_size(px(12.0)).text_color(t.text_primary).child("⇄")),
                    )
                    .child(
                        div()
                            .id("btn-open-b")
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .bg(t.bg_control)
                            .border_1()
                            .border_color(if self.doc_b.is_some() { t.slot_b } else { t.border })
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.bg_control_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_slot_dialog(SlotId::B, cx);
                            }))
                            .child(div().w(px(7.0)).h(px(7.0)).rounded(px(4.0)).bg(t.slot_b))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.text_primary)
                                    .child(label_b),
                            ),
                    ),
            )
            // Center: 5 visual comparison modes
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .p(px(2.0))
                    .rounded(px(7.0))
                    .bg(t.bg_subbar)
                    .border_1()
                    .border_color(t.border)
                    .flex_shrink_0()
                    .children(mode_items.into_iter().map(|(mode, id, label)| {
                        let active = self.mode == mode;
                        div()
                            .id(id)
                            .h(px(24.0))
                            .px(px(8.0))
                            .rounded(px(5.0))
                            .bg(if active { t.accent } else { rgba(0x00000000).into() })
                            .flex()
                            .items_center()
                            .cursor(CursorStyle::PointingHand)
                            .when(!active, |el| el.hover(move |s| s.bg(t.bg_control_hover)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_mode(mode, cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(if active {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::MEDIUM
                                    })
                                    .text_color(if active { t.accent_text } else { t.text_secondary })
                                    .child(label),
                            )
                    })),
            )
            // Right: Export / Copy / Lang / Theme / Updater
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("btn-save-png")
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .bg(t.bg_control)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .tooltip(move |_, cx| SimpleTooltip::build(export_tip.clone(), t, cx))
                            .when(has_both, |el| {
                                el.cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(t.bg_control_hover).border_color(t.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_diff_png_dialog(cx);
                                    }))
                            })
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(if has_both { t.text_primary } else { t.text_muted })
                                    .child(loc.export_png()),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-copy-dib")
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .bg(t.bg_control)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .tooltip(move |_, cx| SimpleTooltip::build(copy_tip.clone(), t, cx))
                            .when(has_both, |el| {
                                el.cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(t.bg_control_hover).border_color(t.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.copy_diff_to_clipboard(cx);
                                    }))
                            })
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(if has_both { t.text_primary } else { t.text_muted })
                                    .child(loc.copy_img()),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-lang")
                            .h(px(28.0))
                            .px(px(7.0))
                            .rounded(px(6.0))
                            .bg(t.bg_control)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.bg_control_hover).border_color(t.accent))
                            .tooltip(move |_, cx| SimpleTooltip::build(lang_tip.clone(), t, cx))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_language(window, cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child(loc.lang.code_label()),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-theme")
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(t.bg_control)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.bg_control_hover).border_color(t.accent))
                            .tooltip(move |_, cx| SimpleTooltip::build(theme_tip.clone(), t, cx))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_theme(cx)))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(t.text_primary)
                                    .child(if t.is_dark { "☀" } else { "☾" }),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-update")
                            .relative()
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded(px(6.0))
                            .bg(t.bg_control)
                            .border_1()
                            .border_color(if has_update { t.accent } else { t.border })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.bg_control_hover).border_color(t.accent))
                            .tooltip(move |_, cx| SimpleTooltip::build(update_tip.clone(), t, cx))
                            .on_click(cx.listener(|this, _, _, cx| this.open_update_modal(cx)))
                            .child(div().text_size(px(13.0)).text_color(t.text_primary).child("↻"))
                            .when(has_update, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .top(px(3.0))
                                        .right(px(3.0))
                                        .w(px(6.0))
                                        .h(px(6.0))
                                        .rounded(px(3.0))
                                        .bg(t.accent),
                                )
                            }),
                    ),
            )
    }

    fn render_inspection_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let loc = self.loc();
        let has_both = self.has_both();

        let zoom_pct = (self
            .canvas
            .current_effective_scale(self.canvas_size(), self.mode)
            * 100.0)
            .round() as i32;
        let region_count = self.analysis.as_ref().map(|a| a.regions.len()).unwrap_or(0);
        let diff_pct = self.analysis.as_ref().map(|a| a.diff_percent).unwrap_or(0.0);
        let region_readout = match (self.active_region, region_count) {
            (Some(idx), n) if n > 0 => format!("{}/{n}", idx + 1),
            (None, n) => format!("{n}"),
            _ => "0".to_string(),
        };

        let boxes_tip: SharedString = loc.boxes_tip().into();
        let prev_tip: SharedString = loc.prev_diff_tip().into();
        let next_tip: SharedString = loc.next_diff_tip().into();
        let reset_tip: SharedString = loc.offset_reset_tip().into();

        div()
            .w_full()
            .h(px(34.0))
            .px(px(10.0))
            .bg(t.bg_subbar)
            .border_b_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            // Left: Zoom controls + Blink auto pill (when Blink active)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .flex_shrink_0()
                    .child(mini_btn("btn-zoom-fit", loc.fit(), self.canvas.is_fit, t).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.canvas.reset_fit();
                            cx.notify();
                        }),
                    ))
                    .child(
                        mini_btn(
                            "btn-zoom-100",
                            "100%",
                            !self.canvas.is_fit && (self.canvas.zoom_factor - 1.0).abs() < 0.02,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.canvas.set_zoom(1.0);
                            cx.notify();
                        })),
                    )
                    .child(mini_btn("btn-zoom-out", "−", false, t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.canvas.step_zoom(0.8, this.canvas_size(), this.mode);
                            cx.notify();
                        },
                    )))
                    .child(
                        div()
                            .min_w(px(38.0))
                            .flex()
                            .justify_center()
                            .text_size(px(11.0))
                            .text_color(t.text_secondary)
                            .child(format!("{zoom_pct}%")),
                    )
                    .child(mini_btn("btn-zoom-in", "+", false, t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.canvas.step_zoom(1.25, this.canvas_size(), this.mode);
                            cx.notify();
                        },
                    )))
                    .when(self.mode == DiffMode::Blink, |el| {
                        let lbl = if self.blink_auto {
                            loc.blink_auto_on()
                        } else {
                            loc.blink_auto_off()
                        };
                        el.child(
                            mini_btn("btn-blink-auto", lbl, self.blink_auto, t).on_click(
                                cx.listener(|this, _, _, cx| this.toggle_blink_auto(cx)),
                            ),
                        )
                    }),
            )
            // Center: Diff sensitivity, bounding boxes, jump navigation, diff %
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(t.text_muted)
                                    .child(loc.threshold_label()),
                            )
                            .child(mini_btn("btn-thresh-dec", "−", false, t).on_click(cx.listener(
                                |this, _, _, cx| this.adjust_threshold(-4, cx),
                            )))
                            .child(
                                div()
                                    .min_w(px(22.0))
                                    .flex()
                                    .justify_center()
                                    .text_size(px(11.0))
                                    .text_color(t.text_primary)
                                    .child(format!("{}", self.settings.diff_threshold)),
                            )
                            .child(mini_btn("btn-thresh-inc", "+", false, t).on_click(cx.listener(
                                |this, _, _, cx| this.adjust_threshold(4, cx),
                            ))),
                    )
                    .child(
                        mini_btn("btn-boxes", loc.boxes_label(), self.settings.show_boxes, t)
                            .tooltip(move |_, cx| SimpleTooltip::build(boxes_tip.clone(), t, cx))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_boxes(cx))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                mini_btn("btn-diff-prev", "◀", false, t)
                                    .tooltip(move |_, cx| {
                                        SimpleTooltip::build(prev_tip.clone(), t, cx)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.jump_diff_region(-1, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .min_w(px(36.0))
                                    .h(px(22.0))
                                    .px(px(5.0))
                                    .rounded(px(4.0))
                                    .bg(t.bg_control)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if region_count > 0 {
                                        t.warn
                                    } else {
                                        t.text_muted
                                    })
                                    .child(region_readout),
                            )
                            .child(
                                mini_btn("btn-diff-next", "▶", false, t)
                                    .tooltip(move |_, cx| {
                                        SimpleTooltip::build(next_tip.clone(), t, cx)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.jump_diff_region(1, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .h(px(22.0))
                            .px(px(7.0))
                            .rounded(px(4.0))
                            .bg(t.bg_control)
                            .border_1()
                            .border_color(if has_both && diff_pct > 0.0 {
                                t.slot_b
                            } else {
                                t.border
                            })
                            .flex()
                            .items_center()
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if !has_both {
                                t.text_muted
                            } else if diff_pct > 0.0 {
                                t.slot_b
                            } else {
                                t.success
                            })
                            .child(if has_both {
                                format!("Δ {diff_pct:.2}%")
                            } else {
                                "Δ —".to_string()
                            }),
                    ),
            )
            // Right: B 1px offset nudge controls
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .mr(px(3.0))
                            .text_size(px(11.0))
                            .text_color(if self.offset_b != (0, 0) {
                                t.accent
                            } else {
                                t.text_muted
                            })
                            .child(format!("B:({:+},{:+})", self.offset_b.0, self.offset_b.1)),
                    )
                    .child(mini_btn("btn-off-l", "←", false, t).on_click(cx.listener(
                        |this, _, _, cx| this.nudge_offset(-1, 0, cx),
                    )))
                    .child(mini_btn("btn-off-r", "→", false, t).on_click(cx.listener(
                        |this, _, _, cx| this.nudge_offset(1, 0, cx),
                    )))
                    .child(mini_btn("btn-off-u", "↑", false, t).on_click(cx.listener(
                        |this, _, _, cx| this.nudge_offset(0, -1, cx),
                    )))
                    .child(mini_btn("btn-off-d", "↓", false, t).on_click(cx.listener(
                        |this, _, _, cx| this.nudge_offset(0, 1, cx),
                    )))
                    .child(
                        mini_btn("btn-off-reset", "0", self.offset_b != (0, 0), t)
                            .tooltip(move |_, cx| SimpleTooltip::build(reset_tip.clone(), t, cx))
                            .on_click(cx.listener(|this, _, _, cx| this.reset_offset(cx))),
                    ),
            )
    }

    fn render_pdf_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.has_pdf() {
            return None;
        }
        let t = self.theme();
        let pa = self.doc_a.as_ref().map(|d| d.page_count()).unwrap_or(1);
        let pb = self.doc_b.as_ref().map(|d| d.page_count()).unwrap_or(1);
        let max_p = PdfPageSync::max_pages(pa, pb);
        let cur_sync = (self.pdf_sync.base_page + 1).min(max_p);
        let cur_a = self.pdf_sync.effective_page_a(pa) + 1;
        let cur_b = self.pdf_sync.effective_page_b(pb) + 1;
        let cur_dpi = self.settings.pdf_dpi;

        Some(
            div()
                .w_full()
                .h(px(30.0))
                .px(px(10.0))
                .bg(t.bg_toolbar)
                .border_b_1()
                .border_color(t.border)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                // Left: Sync PDF page stepper
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .flex_shrink_0()
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.accent)
                                .child("PDF"),
                        )
                        .child(mini_btn("btn-pdf-prev", "◀", false, t).on_click(cx.listener(
                            |this, _, _, cx| this.step_pdf_sync(-1, cx),
                        )))
                        .child(
                            div()
                                .px(px(6.0))
                                .text_size(px(11.0))
                                .text_color(t.text_primary)
                                .child(format!("P {cur_sync} / {max_p}")),
                        )
                        .child(mini_btn("btn-pdf-next", "▶", false, t).on_click(cx.listener(
                            |this, _, _, cx| this.step_pdf_sync(1, cx),
                        ))),
                )
                // Center: Individual A/B page offset adjusters
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .flex_shrink_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(t.slot_a)
                                        .child(format!("A: P{cur_a}/{pa}")),
                                )
                                .when(pa > 1, |el| {
                                    el.child(mini_btn("btn-pdf-a-dec", "−", false, t).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.adjust_pdf_offset(SlotId::A, -1, cx);
                                        }),
                                    ))
                                    .child(mini_btn("btn-pdf-a-inc", "+", false, t).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.adjust_pdf_offset(SlotId::A, 1, cx);
                                        }),
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(t.slot_b)
                                        .child(format!("B: P{cur_b}/{pb}")),
                                )
                                .when(pb > 1, |el| {
                                    el.child(mini_btn("btn-pdf-b-dec", "−", false, t).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.adjust_pdf_offset(SlotId::B, -1, cx);
                                        }),
                                    ))
                                    .child(mini_btn("btn-pdf-b-inc", "+", false, t).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.adjust_pdf_offset(SlotId::B, 1, cx);
                                        }),
                                    ))
                                }),
                        ),
                )
                // Right: DPI selector (150 / 200 / 300)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(3.0))
                        .flex_shrink_0()
                        .child(div().text_size(px(11.0)).text_color(t.text_muted).child("DPI"))
                        .children([150u32, 200, 300].into_iter().map(|dpi| {
                            let id = match dpi {
                                150 => "btn-dpi-150",
                                200 => "btn-dpi-200",
                                _ => "btn-dpi-300",
                            };
                            mini_btn(id, format!("{dpi}"), cur_dpi == dpi, t).on_click(
                                cx.listener(move |this, _, _, cx| this.set_pdf_dpi(dpi, cx)),
                            )
                        })),
                ),
        )
    }

    fn render_empty_workspace(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let loc = self.loc();

        div()
            .flex_1()
            .w_full()
            .bg(t.bg_canvas)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(18.0))
            .px(px(24.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.text_primary)
                            .child(loc.drop_title()),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(t.text_muted)
                            .child(loc.drop_subtitle()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(18.0))
                    .child(
                        div()
                            .id("drop-card-a")
                            .w(px(300.0))
                            .h(px(180.0))
                            .rounded(px(12.0))
                            .bg(t.bg_card)
                            .border_2()
                            .border_color(t.slot_a)
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(10.0))
                            .px(px(16.0))
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.bg_control_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_slot_dialog(SlotId::A, cx);
                            }))
                            .child(
                                div()
                                    .w(px(40.0))
                                    .h(px(40.0))
                                    .rounded(px(20.0))
                                    .bg(rgba(0x06b6d426))
                                    .border_1()
                                    .border_color(t.slot_a)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(18.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.slot_a)
                                    .child("A"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child(loc.open_a()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(t.text_muted)
                                    .child(loc.slot_a_hint()),
                            ),
                    )
                    .child(
                        div()
                            .id("drop-card-b")
                            .w(px(300.0))
                            .h(px(180.0))
                            .rounded(px(12.0))
                            .bg(t.bg_card)
                            .border_2()
                            .border_color(t.slot_b)
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(10.0))
                            .px(px(16.0))
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.bg_control_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_slot_dialog(SlotId::B, cx);
                            }))
                            .child(
                                div()
                                    .w(px(40.0))
                                    .h(px(40.0))
                                    .rounded(px(20.0))
                                    .bg(rgba(0xf43f5e26))
                                    .border_1()
                                    .border_color(t.slot_b)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(18.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.slot_b)
                                    .child("B"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child(loc.open_b()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(t.text_muted)
                                    .child(loc.slot_b_hint()),
                            ),
                    ),
            )
    }

    fn render_status_bar(&self) -> impl IntoElement {
        let t = self.theme();
        let loc = self.loc();

        let left_info = match (&self.doc_a, &self.doc_b) {
            (Some(a), Some(b)) => {
                let (wa, ha) = a.dimensions();
                let (wb, hb) = b.dimensions();
                let px_str = self
                    .analysis
                    .as_ref()
                    .map(|an| format!("  |  {} diff px", an.diff_pixels))
                    .unwrap_or_default();
                format!(
                    "A: {} ({wa}×{ha})  |  B: {} ({wb}×{hb}){px_str}",
                    truncate_chars(&a.display_name, 16),
                    truncate_chars(&b.display_name, 16),
                )
            }
            (Some(a), None) => {
                let (wa, ha) = a.dimensions();
                format!("A: {} ({wa}×{ha})", truncate_chars(&a.display_name, 26))
            }
            (None, Some(b)) => {
                let (wb, hb) = b.dimensions();
                format!("B: {} ({wb}×{hb})", truncate_chars(&b.display_name, 26))
            }
            (None, None) => format!("KasaneDiff v{CURRENT_VERSION}"),
        };

        div()
            .w_full()
            .h(px(26.0))
            .px(px(10.0))
            .bg(t.bg_toolbar)
            .border_t_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(t.text_secondary)
                    .child(left_info),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(10.5))
                    .text_color(t.text_muted)
                    .child(loc.status_shortcuts()),
            )
    }

    fn render_update_modal(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.update_modal_open {
            return None;
        }
        let t = self.theme();
        let loc = self.loc();
        let can_close = !matches!(
            self.update_state,
            UpdateUiState::Downloading { .. } | UpdateUiState::Verifying
        );

        let body: gpui::Div = match &self.update_state {
            UpdateUiState::Idle | UpdateUiState::Checking => div()
                .py(px(10.0))
                .text_size(px(12.5))
                .text_color(t.text_secondary)
                .child(loc.update_checking()),
            UpdateUiState::UpToDate => div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(t.success)
                        .child(loc.update_up_to_date()),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            modal_btn("btn-upd-recheck", loc.update_recheck(), false, t).on_click(
                                cx.listener(|this, _, _, cx| this.start_update_check(true, cx)),
                            ),
                        )
                        .child(
                            modal_btn("btn-upd-web", loc.update_open_page(), false, t).on_click(
                                cx.listener(|this, _, _, cx| {
                                    if let Err(e) = updater::open_fallback_url() {
                                        this.show_toast(e, true, cx);
                                    }
                                }),
                            ),
                        ),
                ),
            UpdateUiState::Available(info) => {
                let info_dl = info.clone();
                let notes = if info.release_notes.trim().is_empty() {
                    "-".to_string()
                } else {
                    truncate_chars(info.release_notes.trim(), 360)
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.accent)
                            .child(format!(
                                "{}: v{} (v{CURRENT_VERSION})",
                                loc.update_available_label(),
                                info.version
                            )),
                    )
                    .child(
                        div()
                            .p(px(10.0))
                            .rounded(px(6.0))
                            .bg(t.bg_subbar)
                            .border_1()
                            .border_color(t.border)
                            .text_size(px(11.5))
                            .text_color(t.text_secondary)
                            .child(notes),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .when(info.can_self_update(), |el| {
                                el.child(
                                    modal_btn(
                                        "btn-upd-download",
                                        loc.update_download_and_apply(),
                                        true,
                                        t,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.start_update_download(info_dl.clone(), cx);
                                        },
                                    )),
                                )
                            })
                            .child(
                                modal_btn("btn-upd-page", loc.update_open_page(), false, t)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Err(e) = updater::open_fallback_url() {
                                            this.show_toast(e, true, cx);
                                        }
                                    })),
                            ),
                    )
            }
            UpdateUiState::Downloading {
                info,
                downloaded,
                total,
            } => {
                let pct = total
                    .filter(|&tot| tot > 0)
                    .map(|tot| ((*downloaded as f32 / tot as f32) * 100.0).clamp(0.0, 100.0))
                    .unwrap_or(0.0);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(t.text_primary)
                            .child(format!("Downloading v{}... ({pct:.0}%)", info.version)),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(8.0))
                            .rounded(px(4.0))
                            .bg(t.bg_subbar)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative((pct / 100.0).max(0.02)))
                                    .bg(t.accent),
                            ),
                    )
            }
            UpdateUiState::Verifying => div()
                .py(px(10.0))
                .text_size(px(12.5))
                .text_color(t.accent)
                .child(loc.update_verifying()),
            UpdateUiState::Ready { version, verified } => {
                let verified_apply = verified.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(t.success)
                            .child(format!("v{version} — SHA-256 Verified")),
                    )
                    .child(
                        modal_btn("btn-upd-restart", loc.update_restart_now(), true, t).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.apply_verified_update(verified_apply.clone(), cx);
                            }),
                        ),
                    )
            }
            UpdateUiState::Error(err) => div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(t.danger)
                        .child(err.clone()),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            modal_btn("btn-upd-retry", loc.update_recheck(), false, t).on_click(
                                cx.listener(|this, _, _, cx| this.start_update_check(true, cx)),
                            ),
                        )
                        .child(
                            modal_btn("btn-upd-fallback", loc.update_open_page(), false, t)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Err(e) = updater::open_fallback_url() {
                                        this.show_toast(e, true, cx);
                                    }
                                })),
                        ),
                ),
        };

        Some(
            div()
                .id("update-modal-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .bg(t.modal_backdrop)
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if can_close {
                            this.update_modal_open = false;
                            cx.notify();
                        }
                    }),
                )
                .child(
                    div()
                        .id("update-modal-card")
                        .w(px(440.0))
                        .p(px(18.0))
                        .rounded(px(10.0))
                        .bg(t.bg_card)
                        .border_1()
                        .border_color(t.border_strong)
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(14.5))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(t.text_primary)
                                        .child(format!(
                                            "{} — KasaneDiff v{CURRENT_VERSION}",
                                            loc.update_modal_title()
                                        )),
                                )
                                .when(can_close, |el| {
                                    el.child(
                                        mini_btn("btn-upd-close-x", "✕", false, t).on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.update_modal_open = false;
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                }),
                        )
                        .child(body)
                        .when(can_close, |el| {
                            el.child(
                                div().flex().justify_end().child(
                                    modal_btn("btn-upd-close", loc.close(), false, t).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.update_modal_open = false;
                                            cx.notify();
                                        }),
                                    ),
                                ),
                            )
                        }),
                ),
        )
    }
}

impl Focusable for KasaneDiffView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for KasaneDiffView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let loc = self.loc();

        let mode_badge: SharedString = match self.mode {
            DiffMode::RedBlue => loc
                .pick(
                    "赤青オーバーレイ（シアン＝Aのみ / レッド＝Bのみ）",
                    "Red/Blue Overlay (Cyan = A only / Red = B only)",
                )
                .into(),
            DiffMode::Heatmap => {
                let pct = self.analysis.as_ref().map(|a| a.diff_percent).unwrap_or(0.0);
                format!(
                    "{} (Δ {pct:.2}%, sens {})",
                    loc.mode_heatmap(),
                    self.settings.diff_threshold
                )
                .into()
            }
            _ => "".into(),
        };

        let label_a: SharedString = self
            .doc_a
            .as_ref()
            .map(|d| format!("A: {}", truncate_chars(&d.display_name, 22)))
            .unwrap_or_else(|| "A".to_string())
            .into();
        let label_b: SharedString = self
            .doc_b
            .as_ref()
            .map(|d| format!("B: {}", truncate_chars(&d.display_name, 22)))
            .unwrap_or_else(|| "B".to_string())
            .into();

        let single_slot_hint = if self.has_any() && !self.has_both() {
            Some(SharedString::from(loc.waiting_other_slot()))
        } else {
            None
        };
        let computing_text = if self.is_busy() {
            Some(SharedString::from(loc.loading_text()))
        } else {
            None
        };

        let paint_input = ComparePaintInput {
            img_a: self.render_a.clone(),
            img_b: self.render_b.clone(),
            red_blue: self.render_red_blue.clone(),
            heatmap: self.render_heatmap.clone(),
            size_a: self.doc_a.as_ref().map(|d| d.dimensions()).unwrap_or((0, 0)),
            size_b: self.doc_b.as_ref().map(|d| d.dimensions()).unwrap_or((0, 0)),
            canvas_size: self.canvas_size(),
            offset_b: self.offset_b,
            mode: self.mode,
            split_ratio: self.canvas.split_ratio,
            blink_show_b: self.blink_show_b,
            zoom_factor: self.canvas.zoom_factor,
            is_fit: self.canvas.is_fit,
            pan_x: self.canvas.pan_x,
            pan_y: self.canvas.pan_y,
            regions: self
                .analysis
                .as_ref()
                .map(|a| a.regions.clone())
                .unwrap_or_default(),
            show_boxes: self.settings.show_boxes,
            active_region: self.active_region,
            hover_img_pos: self.canvas.hover_img_pos,
            is_dragging_divider: self.canvas.drag_kind == CompareDragKind::Divider,
            canvas_bg: t.bg_canvas,
            accent: t.accent,
            label_a,
            label_b,
            mode_badge,
            single_slot_hint,
            computing_text,
        };

        let bounds_slot = std::rc::Rc::clone(&self.canvas.last_bounds);

        div()
            .id("kasanediff-root")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .bg(t.bg_app)
            .text_color(t.text_primary)
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_key_down(cx.listener(Self::on_root_key_down))
            .on_mouse_move(cx.listener(Self::on_root_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_root_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_root_mouse_up))
            .on_drag_move::<ExternalPaths>(cx.listener(|this, _, _, cx| {
                if !this.is_drag_over {
                    this.is_drag_over = true;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.is_drag_over = false;
                let list: Vec<PathBuf> = paths.paths().to_vec();
                let drop_right = Some(
                    f32::from(window.mouse_position().x)
                        > f32::from(window.viewport_size().width) * 0.5,
                );
                if !list.is_empty() {
                    this.load_paths_auto(list, drop_right, cx);
                }
                cx.notify();
            }))
            // Row 1: Primary toolbar
            .child(self.render_toolbar(cx))
            // Row 2: Inspection controls bar
            .child(self.render_inspection_bar(cx))
            // Optional Row 3: Contextual PDF controls bar
            .children(self.render_pdf_bar(cx))
            // Main workspace
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .overflow_hidden()
                    .when(!self.has_any(), |el| el.child(self.render_empty_workspace(cx)))
                    .when(self.has_any(), |el| {
                        el.child(render_compare_canvas(
                            paint_input,
                            bounds_slot,
                            Self::on_canvas_mouse_down,
                            Self::on_canvas_wheel,
                            cx,
                        ))
                    })
                    .when_some(self.toast.clone(), |el, (msg, is_err)| {
                        el.child(
                            div()
                                .absolute()
                                .bottom(px(12.0))
                                .right(px(12.0))
                                .max_w(px(460.0))
                                .px(px(12.0))
                                .py(px(7.0))
                                .rounded(px(7.0))
                                .bg(if is_err { rgb(0x7f1d1d) } else { rgb(0x0f172a) })
                                .border_1()
                                .border_color(if is_err { t.danger } else { t.accent })
                                .text_size(px(11.5))
                                .text_color(rgb(0xf8fafc))
                                .child(msg),
                        )
                    }),
            )
            // Bottom status bar
            .child(self.render_status_bar())
            // Drag-over visual shield
            .when(self.is_drag_over, |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(rgba(0x06b6d422))
                        .border_2()
                        .border_color(t.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .px(px(18.0))
                                .py(px(10.0))
                                .rounded(px(8.0))
                                .bg(rgb(0x0f172a))
                                .border_1()
                                .border_color(t.accent)
                                .text_size(px(13.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(0xf8fafc))
                                .child(loc.drop_overlay_text()),
                        ),
                )
            })
            // Update modal (.occlude())
            .children(self.render_update_modal(cx))
            // Native file dialog open shield (.occlude())
            .when(self.is_dialog_open, |el| {
                el.child(
                    div()
                        .id("dialog-open-shield")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .bg(rgba(0x02061744)),
                )
            })
    }
}

fn mini_btn(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    t: Theme,
) -> gpui::Stateful<gpui::Div> {
    let label = label.into();
    div()
        .id(id)
        .h(px(22.0))
        .min_w(px(22.0))
        .px(px(6.0))
        .rounded(px(4.0))
        .bg(if active { t.accent } else { t.bg_control })
        .border_1()
        .border_color(if active { t.accent } else { t.border })
        .flex()
        .items_center()
        .justify_center()
        .cursor(CursorStyle::PointingHand)
        .when(!active, |el| {
            el.hover(move |s| s.bg(t.bg_control_hover).border_color(t.accent))
        })
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(if active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .text_color(if active { t.accent_text } else { t.text_primary })
                .child(label),
        )
}

fn modal_btn(
    id: &'static str,
    label: impl Into<SharedString>,
    primary: bool,
    t: Theme,
) -> gpui::Stateful<gpui::Div> {
    let label = label.into();
    div()
        .id(id)
        .h(px(30.0))
        .px(px(12.0))
        .rounded(px(6.0))
        .bg(if primary { t.accent } else { t.bg_control })
        .border_1()
        .border_color(if primary { t.accent } else { t.border_strong })
        .flex()
        .items_center()
        .justify_center()
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| {
            if primary {
                s.bg(t.accent_hover)
            } else {
                s.bg(t.bg_control_hover)
            }
        })
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(if primary { t.accent_text } else { t.text_primary })
                .child(label),
        )
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else if max_chars <= 1 {
        "…".to_string()
    } else {
        let mut out: String = s.chars().take(max_chars - 1).collect();
        out.push('…');
        out
    }
}
