use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{
    App, BorderStyle, Bounds, ContentMask, Context, Corners, CursorStyle, ExternalPaths,
    FocusHandle, Focusable, KeyBinding, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Render, RenderImage, ScrollEvent, SharedString, Subscription,
    Window, actions, canvas, div, fill, point, prelude::*, px, quad, rgb, rgba, size,
};

use crate::diff_engine::{
    DiffAnalysis, DiffChecklistState, DiffMode, OverlayStyle, auto_align_images,
    build_minimap_render_image, build_region_thumbnails, compute_diff, render_export_image,
    rgba_to_render_image, step_region_index,
};
use crate::folder_diff::{
    self, FolderCompareSession, FolderPairEntry, FolderPairStatus, PairEvalUpdate,
};
use crate::html_report::{
    FOLDER_REPORT_MAX_IMG_WIDTH, FolderReportData, FolderReportEntryData, SinglePairReportData,
    current_timestamp_string, encode_png_data_uri, generate_folder_report_html,
    generate_single_pair_html,
};
use crate::i18n::Texts;
use crate::loader::{
    LoadedDoc, PasteAction, SlotId, is_supported_path, load_document, next_paste_action,
};
use crate::pdf_runtime::PdfPageSync;
use crate::sample_pair;
use crate::sendto;
use crate::settings::{
    AppSettings, LoupeMode, OverlayPalette, StoredWindowBounds, ThemeMode, save_settings,
};
use crate::ui::command_palette::{
    CommandPaletteState, PaletteItem, PaletteLabels, PaletteSelectNext, PaletteSelectPrev,
    filter_items, keycap, render_command_palette,
};
use crate::ui::compare_canvas::{
    CompareCanvasState, CompareDragKind, ComparePaintInput, render_compare_canvas,
};
use crate::ui::text_input::TextInputEvent;
use crate::ui::theme::{SimpleTooltip, Theme};
#[cfg(feature = "offline")]
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
#[cfg(not(feature = "offline"))]
use crate::updater::{
    self, CURRENT_VERSION, CheckOutcome, UpdateInfo, UpdateProgress, VerifiedUpdate,
};
use crate::win32::{
    ClipboardPayload, HwndHandle, copy_rgba_to_clipboard_cf_dib, extract_hwnd,
    read_clipboard_payload,
};

actions!(kasanediff_app, [ToggleCommandPalette]);

pub fn register_key_bindings(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("ctrl-k", ToggleCommandPalette, None)]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaletteAction {
    OpenA,
    OpenB,
    TrySample,
    OpenFolderCompare,
    ExportHtmlReport,
    SavePng,
    CopyDiff,
    PasteClipboard,
    AutoAlign,
    SwapAB,
    ModeRedBlue,
    ModeSwipe,
    ModeSideBySide,
    ModeBlink,
    ModeHeatmap,
    ToggleLoupe,
    ToggleChecklist,
    ToggleMinimap,
    ToggleBoxes,
    ToggleTheme,
    ToggleLanguage,
    ToggleSendTo,
    #[cfg(not(feature = "offline"))]
    CheckUpdates,
    ClearWorkspace,
}

enum FolderScanMsg {
    Paired(Vec<FolderPairEntry>),
    Updated(PairEvalUpdate),
    Done,
    Failed(String),
}

#[cfg(not(feature = "offline"))]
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
    render_minimap: Option<Arc<RenderImage>>,
    region_thumbs: Vec<(Arc<RenderImage>, u32, u32)>,
    checklist: DiffChecklistState,
    mode: DiffMode,
    offset_b: (i32, i32),
    active_region: Option<usize>,

    // Loupe state (toggle via L / toolbar, or temporary right-drag hold)
    loupe_enabled: bool,
    loupe_hold: bool,

    // Interactive slider & minimap drag states
    is_dragging_fade: bool,
    fade_slider_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    is_dragging_minimap: bool,
    minimap_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,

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
    align_gen: u64,
    paste_seq: u64,
    is_loading_a: bool,
    is_loading_b: bool,
    is_diffing: bool,
    is_aligning: bool,
    is_drag_over: bool,
    is_dialog_open: bool,

    // Toast notification
    toast: Option<(String, bool)>,
    toast_gen: u64,

    // Self-updater
    #[cfg(not(feature = "offline"))]
    update_available: Option<UpdateInfo>,
    #[cfg(not(feature = "offline"))]
    update_modal_open: bool,
    #[cfg(not(feature = "offline"))]
    update_state: UpdateUiState,

    // v0.3.0: Command Palette, SendTo, Folder Batch Compare, HTML Export
    palette: CommandPaletteState,
    _palette_sub: Subscription,
    sendto_registered: bool,
    folder_session: Option<FolderCompareSession>,
    folder_panel_open: bool,
    folder_modal_open: bool,
    folder_pick_a: Option<PathBuf>,
    folder_pick_b: Option<PathBuf>,
    folder_scan_gen: u64,
    folder_scan_cancel: Arc<AtomicBool>,
    is_exporting_html: bool,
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
        let initial_theme = Theme::from_mode(settings.theme);
        let initial_placeholder = Texts::new(settings.language).palette_placeholder();
        let palette = CommandPaletteState::new(initial_placeholder, initial_theme, cx);
        let palette_sub = cx.subscribe_in(
            &palette.input,
            window,
            |view, _input, event: &TextInputEvent, window, cx| match event {
                TextInputEvent::Changed => {
                    view.palette.selected_index = 0;
                    cx.notify();
                }
                TextInputEvent::Submit => {
                    view.execute_selected_palette_item(window, cx);
                }
                TextInputEvent::Escape => {
                    view.close_command_palette(window, cx);
                }
            },
        );
        let sendto_registered = sendto::is_registered();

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
            render_minimap: None,
            region_thumbs: Vec::new(),
            checklist: DiffChecklistState::default(),
            mode: DiffMode::RedBlue,
            offset_b: (0, 0),
            active_region: None,
            loupe_enabled: false,
            loupe_hold: false,
            is_dragging_fade: false,
            fade_slider_bounds: Rc::new(Cell::new(None)),
            is_dragging_minimap: false,
            minimap_bounds: Rc::new(Cell::new(None)),
            blink_auto: true,
            blink_show_b: false,
            blink_gen: 0,
            canvas: CompareCanvasState::default(),
            load_gen_a: 0,
            load_gen_b: 0,
            diff_gen: 0,
            align_gen: 0,
            paste_seq: 0,
            is_loading_a: false,
            is_loading_b: false,
            is_diffing: false,
            is_aligning: false,
            is_drag_over: false,
            is_dialog_open: false,
            toast: None,
            toast_gen: 0,
            #[cfg(not(feature = "offline"))]
            update_available: None,
            #[cfg(not(feature = "offline"))]
            update_modal_open: false,
            #[cfg(not(feature = "offline"))]
            update_state: UpdateUiState::Idle,
            palette,
            _palette_sub: palette_sub,
            sendto_registered,
            folder_session: None,
            folder_panel_open: false,
            folder_modal_open: false,
            folder_pick_a: None,
            folder_pick_b: None,
            folder_scan_gen: 0,
            folder_scan_cancel: Arc::new(AtomicBool::new(false)),
            is_exporting_html: false,
        };

        // Load CLI / SendTo paths (supports 2 folders, 1 folder, 2 files, or 1 file)
        if !cli_paths.is_empty() {
            view.load_paths_auto(cli_paths, None, cx);
        }

        // Background 24h auto update check
        #[cfg(not(feature = "offline"))]
        {
            let now = updater::current_epoch_secs();
            if updater::should_auto_check(
                view.settings.auto_check_updates,
                view.settings.last_update_check_epoch,
                now,
            ) {
                view.start_update_check(false, cx);
            }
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

    fn is_update_modal_open(&self) -> bool {
        #[cfg(not(feature = "offline"))]
        {
            self.update_modal_open
        }
        #[cfg(feature = "offline")]
        {
            false
        }
    }

    fn close_update_modal_if_allowed(&mut self) -> bool {
        #[cfg(not(feature = "offline"))]
        {
            if self.update_modal_open
                && !matches!(
                    self.update_state,
                    UpdateUiState::Downloading { .. } | UpdateUiState::Verifying
                )
            {
                self.update_modal_open = false;
                return true;
            }
        }
        false
    }

    fn is_modal_blocking(&self) -> bool {
        self.is_dialog_open
            || self.is_update_modal_open()
            || self.folder_modal_open
            || self.palette.open
    }

    fn is_busy(&self) -> bool {
        self.is_loading_a
            || self.is_loading_b
            || self.is_diffing
            || self.is_aligning
            || self.is_exporting_html
    }

    fn can_export_html(&self) -> bool {
        self.has_both() || self.folder_session.is_some()
    }

    fn loupe_active(&self) -> bool {
        self.loupe_enabled || self.loupe_hold
    }

    fn cancel_in_flight_align(&mut self) {
        self.align_gen = self.align_gen.wrapping_add(1);
        self.is_aligning = false;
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
        let dirs: Vec<PathBuf> = paths.iter().filter(|p| p.is_dir()).cloned().collect();
        if dirs.len() >= 2 {
            self.start_folder_compare(dirs[0].clone(), dirs[1].clone(), cx);
            return;
        }

        let valid: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| p.is_file() && is_supported_path(p))
            .collect();

        if valid.is_empty() && dirs.len() == 1 {
            let dir = dirs.into_iter().next().unwrap();
            if self.folder_modal_open && self.folder_pick_a.is_some() && self.folder_pick_b.is_none()
            {
                let dir_a = self.folder_pick_a.clone().unwrap();
                self.folder_pick_b = Some(dir.clone());
                self.start_folder_compare(dir_a, dir, cx);
            } else {
                self.folder_pick_a = Some(dir);
                self.folder_modal_open = true;
                let msg = self.loc().folder_drop_only_one_hint().to_string();
                self.show_toast(msg, false, cx);
            }
            return;
        }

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
        self.cancel_in_flight_align();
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
        self.cancel_in_flight_align();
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
        self.cancel_in_flight_align();
        self.load_gen_a = self.load_gen_a.wrapping_add(1);
        self.load_gen_b = self.load_gen_b.wrapping_add(1);
        self.is_loading_a = false;
        self.is_loading_b = false;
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
    // Clipboard Paste (Ctrl+V 2-tap Auto-Shift + Explicit A/B Slot Paste)
    // =========================================================================
    fn paste_from_clipboard(&mut self, explicit_slot: Option<SlotId>, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let res = read_clipboard_payload();
            let _ = tx.send_blocking(res);
        });

        cx.spawn(async move |this, cx| {
            let Ok(res) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                if view.is_modal_blocking() {
                    return;
                }
                match res {
                    Ok(ClipboardPayload::Files(paths)) => {
                        let valid: Vec<PathBuf> = paths
                            .into_iter()
                            .filter(|p| p.is_file() && is_supported_path(p))
                            .collect();
                        if valid.is_empty() {
                            let msg = view.loc().toast_clipboard_empty().to_string();
                            view.show_toast(msg, true, cx);
                            return;
                        }
                        if explicit_slot.is_none() && valid.len() >= 2 {
                            view.cancel_in_flight_align();
                            view.load_paths_auto(valid, None, cx);
                            return;
                        }
                        let path = valid.into_iter().next().unwrap();
                        let action = next_paste_action(
                            view.doc_a.is_some(),
                            view.doc_b.is_some(),
                            explicit_slot,
                        );
                        view.cancel_in_flight_align();
                        match action {
                            PasteAction::SetA => {
                                view.load_single_slot(SlotId::A, path, cx);
                                let msg = view.loc().toast_pasted_a().to_string();
                                view.show_toast(msg, false, cx);
                            }
                            PasteAction::SetB => {
                                view.load_single_slot(SlotId::B, path, cx);
                                let msg = view.loc().toast_pasted_b().to_string();
                                view.show_toast(msg, false, cx);
                            }
                            PasteAction::ShiftBToAAndSetB => {
                                view.doc_a = view.doc_b.take();
                                view.render_a = view.render_b.take();
                                view.pdf_sync.offset_a = view.pdf_sync.offset_b;
                                view.load_single_slot(SlotId::B, path, cx);
                                let msg = view.loc().toast_pasted_shift().to_string();
                                view.show_toast(msg, false, cx);
                            }
                        }
                    }
                    Ok(ClipboardPayload::Image(rgba)) => {
                        view.cancel_in_flight_align();
                        view.paste_seq = view.paste_seq.wrapping_add(1);
                        let name = view.loc().clipboard_doc_name(view.paste_seq);
                        let tex = rgba_to_render_image(&rgba);
                        let doc = Arc::new(LoadedDoc::from_clipboard_image(name, rgba));
                        let action = next_paste_action(
                            view.doc_a.is_some(),
                            view.doc_b.is_some(),
                            explicit_slot,
                        );
                        let toast_msg = match action {
                            PasteAction::SetA => {
                                view.load_gen_a = view.load_gen_a.wrapping_add(1);
                                view.is_loading_a = false;
                                view.doc_a = Some(doc);
                                view.render_a = Some(tex);
                                view.pdf_sync.offset_a = 0;
                                view.loc().toast_pasted_a().to_string()
                            }
                            PasteAction::SetB => {
                                view.load_gen_b = view.load_gen_b.wrapping_add(1);
                                view.is_loading_b = false;
                                view.doc_b = Some(doc);
                                view.render_b = Some(tex);
                                view.pdf_sync.offset_b = 0;
                                view.loc().toast_pasted_b().to_string()
                            }
                            PasteAction::ShiftBToAAndSetB => {
                                view.load_gen_a = view.load_gen_a.wrapping_add(1);
                                view.load_gen_b = view.load_gen_b.wrapping_add(1);
                                view.is_loading_a = false;
                                view.is_loading_b = false;
                                view.doc_a = view.doc_b.take();
                                view.render_a = view.render_b.take();
                                view.pdf_sync.offset_a = view.pdf_sync.offset_b;
                                view.doc_b = Some(doc);
                                view.render_b = Some(tex);
                                view.pdf_sync.offset_b = 0;
                                view.loc().toast_pasted_shift().to_string()
                            }
                        };
                        view.offset_b = (0, 0);
                        view.active_region = None;
                        view.canvas.reset_fit();
                        view.schedule_diff_recompute(cx);
                        view.ensure_blink_loop(cx);
                        view.show_toast(toast_msg, false, cx);
                    }
                    Err(_) => {
                        let msg = view.loc().toast_clipboard_empty().to_string();
                        view.show_toast(msg, true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // =========================================================================
    // Auto-Align, Diff Computation, Checklist, Minimap, Loupe, Fade & Palette
    // =========================================================================
    fn run_auto_align(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() || !self.has_both() || self.is_aligning {
            return;
        }
        let (Some(doc_a), Some(doc_b)) = (self.doc_a.clone(), self.doc_b.clone()) else {
            return;
        };
        self.align_gen = self.align_gen.wrapping_add(1);
        let expected_gen = self.align_gen;
        self.is_aligning = true;
        cx.notify();

        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let res = auto_align_images(&doc_a.rgba, &doc_b.rgba, 120);
            let _ = tx.send_blocking(res);
        });

        cx.spawn(async move |this, cx| {
            let Ok(res) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                if view.align_gen != expected_gen {
                    return;
                }
                view.is_aligning = false;
                view.offset_b = (res.dx, res.dy);
                view.schedule_diff_recompute(cx);
                let msg = view.loc().toast_auto_aligned(res.dx, res.dy, res.elapsed_ms);
                view.show_toast(msg, false, cx);
            });
        })
        .detach();
    }

    fn schedule_diff_recompute(&mut self, cx: &mut Context<Self>) {
        let (Some(doc_a), Some(doc_b)) = (self.doc_a.clone(), self.doc_b.clone()) else {
            self.analysis = None;
            self.render_red_blue = None;
            self.render_heatmap = None;
            self.render_minimap = None;
            self.region_thumbs.clear();
            self.checklist.reset(0);
            self.active_region = None;
            cx.notify();
            return;
        };

        let (dx, dy) = self.offset_b;
        let threshold = self.settings.diff_threshold;
        let style = OverlayStyle {
            match_fade: self.settings.match_fade,
            palette: self.settings.overlay_palette,
        };
        self.diff_gen = self.diff_gen.wrapping_add(1);
        let expected_gen = self.diff_gen;
        self.is_diffing = true;
        cx.notify();

        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let analysis = compute_diff(&doc_a.rgba, &doc_b.rgba, dx, dy, threshold, style);
            let rb_tex = rgba_to_render_image(&analysis.red_blue);
            let hm_tex = rgba_to_render_image(&analysis.heatmap);
            let mm_tex = build_minimap_render_image(&analysis.red_blue, 220, 150);
            let thumbs = build_region_thumbnails(&analysis.red_blue, &analysis.regions, 80);
            let _ = tx.send_blocking((Arc::new(analysis), rb_tex, hm_tex, mm_tex, thumbs));
        });

        cx.spawn(async move |this, cx| {
            let Ok((analysis, rb_tex, hm_tex, mm_tex, thumbs)) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                if view.diff_gen != expected_gen {
                    return;
                }
                view.is_diffing = false;
                let same_regions = view
                    .analysis
                    .as_ref()
                    .is_some_and(|prev| prev.regions == analysis.regions);
                if !same_regions {
                    view.checklist.reset(analysis.regions.len());
                }
                let region_count = analysis.regions.len();
                if let Some(cur) = view.active_region
                    && cur >= region_count
                {
                    view.active_region = None;
                }
                view.analysis = Some(analysis);
                view.render_red_blue = Some(rb_tex);
                view.render_heatmap = Some(hm_tex);
                view.render_minimap = Some(mm_tex);
                view.region_thumbs = thumbs;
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
        self.cancel_in_flight_align();
        self.offset_b.0 = (self.offset_b.0 + dx).clamp(-2000, 2000);
        self.offset_b.1 = (self.offset_b.1 + dy).clamp(-2000, 2000);
        self.schedule_diff_recompute(cx);
    }

    fn reset_offset(&mut self, cx: &mut Context<Self>) {
        if self.offset_b == (0, 0) {
            return;
        }
        self.cancel_in_flight_align();
        self.offset_b = (0, 0);
        self.schedule_diff_recompute(cx);
        let msg = self.loc().toast_offset_reset().to_string();
        self.show_toast(msg, false, cx);
    }

    fn set_match_fade(&mut self, fade: u8, persist: bool, cx: &mut Context<Self>) {
        let clamped = fade.min(100);
        if self.settings.match_fade == clamped {
            if persist {
                save_settings(&self.settings);
            }
            return;
        }
        self.settings.match_fade = clamped;
        if persist {
            save_settings(&self.settings);
        }
        self.schedule_diff_recompute(cx);
        cx.notify();
    }

    fn update_fade_from_mouse_x(&mut self, mouse_x: Pixels, persist: bool, cx: &mut Context<Self>) {
        if let Some(b) = self.fade_slider_bounds.get() {
            let w = f32::from(b.size.width).max(1.0);
            let t = ((f32::from(mouse_x) - f32::from(b.origin.x)) / w).clamp(0.0, 1.0);
            let val = (t * 100.0).round() as u8;
            self.set_match_fade(val, persist, cx);
        }
    }

    fn set_overlay_palette(&mut self, palette: OverlayPalette, cx: &mut Context<Self>) {
        if self.settings.overlay_palette == palette {
            return;
        }
        self.settings.overlay_palette = palette;
        save_settings(&self.settings);
        self.schedule_diff_recompute(cx);
        cx.notify();
    }

    fn toggle_loupe(&mut self, cx: &mut Context<Self>) {
        if !self.has_both() {
            return;
        }
        self.loupe_enabled = !self.loupe_enabled;
        cx.notify();
    }

    fn set_loupe_mode(&mut self, mode: LoupeMode, cx: &mut Context<Self>) {
        if self.settings.loupe_mode == mode {
            return;
        }
        self.settings.loupe_mode = mode;
        save_settings(&self.settings);
        cx.notify();
    }

    fn cycle_loupe_mode(&mut self, cx: &mut Context<Self>) {
        let next = self.settings.loupe_mode.next();
        self.set_loupe_mode(next, cx);
    }

    fn toggle_checklist(&mut self, cx: &mut Context<Self>) {
        self.settings.show_checklist = !self.settings.show_checklist;
        save_settings(&self.settings);
        cx.notify();
    }

    fn toggle_minimap(&mut self, cx: &mut Context<Self>) {
        self.settings.show_minimap = !self.settings.show_minimap;
        save_settings(&self.settings);
        cx.notify();
    }

    fn jump_to_region_index(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some(ref analysis) = self.analysis else {
            return;
        };
        let Some(&rect) = analysis.regions.get(idx) else {
            return;
        };
        self.active_region = Some(idx);
        let csize = (analysis.canvas_w, analysis.canvas_h);
        self.canvas.jump_to_rect(rect, csize, self.mode);
        if !self.settings.show_boxes {
            self.settings.show_boxes = true;
            save_settings(&self.settings);
        }
        cx.notify();
    }

    fn toggle_region_checked(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.checklist.toggle(idx);
        cx.notify();
    }

    fn navigate_minimap_from_mouse(
        &mut self,
        mouse_pos: Point<Pixels>,
        zoom_in_if_fit: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(bounds) = self.minimap_bounds.get() else {
            return;
        };
        let csize = self.canvas_size();
        if csize.0 == 0 || csize.1 == 0 {
            return;
        }
        let bw = f32::from(bounds.size.width).max(1.0);
        let bh = f32::from(bounds.size.height).max(1.0);
        let u = ((f32::from(mouse_pos.x) - f32::from(bounds.origin.x)) / bw).clamp(0.0, 1.0);
        let v = ((f32::from(mouse_pos.y) - f32::from(bounds.origin.y)) / bh).clamp(0.0, 1.0);
        let ix = u * csize.0 as f32;
        let iy = v * csize.1 as f32;
        self.canvas
            .center_on_image_point(ix, iy, csize, self.mode, zoom_in_if_fit);
        cx.notify();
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
    // v0.3.0: HTML Diff Report Export (Single Pair & Folder Batch)
    // =========================================================================
    fn export_html_report_dialog(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() || !self.can_export_html() || self.is_exporting_html {
            return;
        }
        if self.folder_session.as_ref().is_some_and(|s| s.scanning) {
            let msg = self.loc().pick(
                "フォルダのスキャン完了後に HTML レポートを書き出してください",
                "Please wait for folder scanning to finish before exporting HTML report",
            );
            self.show_toast(msg, false, cx);
            return;
        }
        let loc = self.loc();
        let lang = loc.lang;
        let default_name = if self.folder_session.is_some() {
            "kasanediff_folder_report.html"
        } else {
            "kasanediff_diff_report.html"
        };

        // Snapshot data before opening the async save dialog
        let folder_snapshot = self.folder_session.clone();
        let single_snapshot = if folder_snapshot.is_none() {
            let (Some(doc_a), Some(doc_b), Some(analysis), Some(diff_img)) = (
                self.doc_a.clone(),
                self.doc_b.clone(),
                self.analysis.clone(),
                self.build_current_export(),
            ) else {
                return;
            };
            let checked_flags: Vec<bool> = (0..analysis.regions.len())
                .map(|i| self.checklist.is_checked(i))
                .collect();
            Some(SinglePairReportData {
                lang,
                generated_at: current_timestamp_string(),
                name_a: doc_a.display_name.clone(),
                path_a: doc_a.path.display().to_string(),
                dims_a: doc_a.dimensions(),
                name_b: doc_b.display_name.clone(),
                path_b: doc_b.path.display().to_string(),
                dims_b: doc_b.dimensions(),
                mode: self.mode,
                threshold: self.settings.diff_threshold,
                offset_b: self.offset_b,
                diff_percent: analysis.diff_percent,
                diff_pixels: analysis.diff_pixels,
                regions: analysis.regions.clone(),
                checked_flags,
                diff_image: diff_img,
            })
        } else {
            None
        };

        let threshold = self.settings.diff_threshold;
        let pdf_dpi = self.settings.pdf_dpi;
        let overlay_style = OverlayStyle {
            match_fade: self.settings.match_fade,
            palette: self.settings.overlay_palette,
        };
        let show_boxes = self.settings.show_boxes;

        self.is_dialog_open = true;
        cx.notify();

        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title(loc.dialog_save_html_title())
            .set_file_name(default_name)
            .add_filter("HTML Report", &["html", "htm"]);
        if let Some(hwnd) = self.main_hwnd.as_ref() {
            dialog = dialog.set_parent(hwnd);
        }

        cx.spawn(async move |this, cx| {
            let target = dialog.save_file().await.map(|h| h.path().to_path_buf());
            let Some(path) = target else {
                let _ = this.update(cx, |view, cx| {
                    view.is_dialog_open = false;
                    cx.notify();
                });
                return;
            };

            let _ = this.update(cx, |view, cx| {
                view.is_dialog_open = false;
                view.is_exporting_html = true;
                let msg = view.loc().toast_html_exporting().to_string();
                view.show_toast(msg, false, cx);
            });

            let (tx, rx) = async_channel::bounded(1);
            std::thread::spawn(move || {
                let res = (|| -> Result<PathBuf, String> {
                    let html = if let Some(session) = folder_snapshot {
                        let mut report_entries = Vec::with_capacity(session.entries.len());
                        for e in &session.entries {
                            let diff_image_data_uri = if e.status == FolderPairStatus::Different
                                && let (Some(pa), Some(pb)) = (&e.path_a, &e.path_b)
                                && let (Ok(da), Ok(db)) = (
                                    load_document(pa, 0, pdf_dpi),
                                    load_document(pb, 0, pdf_dpi),
                                )
                            {
                                let an = compute_diff(
                                    &da.rgba,
                                    &db.rgba,
                                    0,
                                    0,
                                    threshold,
                                    overlay_style,
                                );
                                let rendered = render_export_image(
                                    &da.rgba,
                                    &db.rgba,
                                    &an,
                                    DiffMode::RedBlue,
                                    0,
                                    0,
                                    0.5,
                                    false,
                                    show_boxes,
                                    None,
                                );
                                encode_png_data_uri(&rendered, FOLDER_REPORT_MAX_IMG_WIDTH).ok()
                            } else {
                                None
                            };
                            report_entries.push(FolderReportEntryData {
                                rel_path: e.rel_path.clone(),
                                status: e.status,
                                diff_percent: e.diff_percent,
                                diff_regions: e.diff_regions,
                                diff_pixels: e.diff_pixels,
                                reviewed: e.reviewed,
                                error_msg: e.error_msg.clone(),
                                diff_image_data_uri,
                            });
                        }
                        generate_folder_report_html(&FolderReportData {
                            lang,
                            generated_at: current_timestamp_string(),
                            dir_a: session.dir_a.display().to_string(),
                            dir_b: session.dir_b.display().to_string(),
                            threshold,
                            entries: report_entries,
                        })?
                    } else if let Some(single) = single_snapshot {
                        generate_single_pair_html(&single)?
                    } else {
                        return Err("Nothing to export.".to_string());
                    };
                    std::fs::write(&path, html.as_bytes())
                        .map_err(|e| format!("Failed to write HTML report: {e}"))?;
                    Ok(path)
                })();
                let _ = tx.send_blocking(res);
            });

            let Ok(res) = rx.recv().await else {
                let _ = this.update(cx, |view, cx| {
                    view.is_exporting_html = false;
                    cx.notify();
                });
                return;
            };

            let _ = this.update(cx, |view, cx| {
                view.is_exporting_html = false;
                match res {
                    Ok(saved_path) => {
                        let name = saved_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("kasanediff_report.html");
                        let msg = format!("{}{name}", view.loc().toast_html_saved_prefix());
                        view.show_toast(msg, false, cx);
                    }
                    Err(err) => view.show_toast(err, true, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // =========================================================================
    // v0.3.0: Sample Drawings, SendTo, Clear Workspace
    // =========================================================================
    fn load_sample_pair(&mut self, cx: &mut Context<Self>) {
        if self.is_modal_blocking() {
            return;
        }
        self.folder_session = None;
        self.folder_panel_open = false;
        self.folder_scan_cancel.store(true, Ordering::Relaxed);
        self.mode = DiffMode::RedBlue;
        if !self.settings.show_checklist {
            self.settings.show_checklist = true;
            save_settings(&self.settings);
        }

        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let res = sample_pair::generate_sample_pair();
            let _ = tx.send_blocking(res);
        });

        cx.spawn(async move |this, cx| {
            let Ok(res) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |view, cx| match res {
                Ok((path_a, path_b)) => {
                    view.pdf_sync.reset();
                    view.offset_b = (0, 0);
                    view.active_region = None;
                    view.load_pair(path_a, path_b, cx);
                    let msg = view.loc().toast_sample_loaded().to_string();
                    view.show_toast(msg, false, cx);
                }
                Err(err) => view.show_toast(err, true, cx),
            });
        })
        .detach();
    }

    fn toggle_sendto(&mut self, cx: &mut Context<Self>) {
        let currently = sendto::is_registered();
        let res = if currently {
            sendto::unregister().map(|_| false)
        } else {
            sendto::register().map(|_| true)
        };
        match res {
            Ok(now_registered) => {
                self.sendto_registered = now_registered;
                let msg = if now_registered {
                    self.loc().toast_sendto_registered().to_string()
                } else {
                    self.loc().toast_sendto_unregistered().to_string()
                };
                self.show_toast(msg, false, cx);
            }
            Err(err) => {
                self.sendto_registered = sendto::is_registered();
                self.show_toast(err, true, cx);
            }
        }
    }

    fn clear_workspace(&mut self, cx: &mut Context<Self>) {
        self.cancel_in_flight_align();
        self.folder_scan_cancel.store(true, Ordering::Relaxed);
        self.load_gen_a = self.load_gen_a.wrapping_add(1);
        self.load_gen_b = self.load_gen_b.wrapping_add(1);
        self.diff_gen = self.diff_gen.wrapping_add(1);
        self.is_loading_a = false;
        self.is_loading_b = false;
        self.is_diffing = false;
        self.doc_a = None;
        self.doc_b = None;
        self.render_a = None;
        self.render_b = None;
        self.analysis = None;
        self.render_red_blue = None;
        self.render_heatmap = None;
        self.render_minimap = None;
        self.region_thumbs.clear();
        self.checklist.reset(0);
        self.active_region = None;
        self.offset_b = (0, 0);
        self.loupe_enabled = false;
        self.loupe_hold = false;
        self.folder_session = None;
        self.folder_panel_open = false;
        self.canvas.reset_fit();
        let msg = self.loc().toast_cleared().to_string();
        self.show_toast(msg, false, cx);
    }

    // =========================================================================
    // v0.3.0: Folder Batch Compare Mode
    // =========================================================================
    fn open_folder_modal(&mut self, cx: &mut Context<Self>) {
        if self.is_dialog_open || self.is_update_modal_open() {
            return;
        }
        if let Some(ref s) = self.folder_session {
            self.folder_pick_a = Some(s.dir_a.clone());
            self.folder_pick_b = Some(s.dir_b.clone());
        }
        self.folder_modal_open = true;
        cx.notify();
    }

    fn toggle_or_open_folder_compare(&mut self, cx: &mut Context<Self>) {
        if self.folder_session.is_some() {
            self.folder_panel_open = !self.folder_panel_open;
            cx.notify();
        } else {
            self.open_folder_modal(cx);
        }
    }

    fn pick_folder_dialog(&mut self, slot: SlotId, cx: &mut Context<Self>) {
        if self.is_dialog_open {
            return;
        }
        self.is_dialog_open = true;
        cx.notify();

        let loc = self.loc();
        let title = match slot {
            SlotId::A => loc.folder_dialog_a(),
            SlotId::B => loc.folder_dialog_b(),
        };
        let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
        if let Some(hwnd) = self.main_hwnd.as_ref() {
            dialog = dialog.set_parent(hwnd);
        }

        cx.spawn(async move |this, cx| {
            let picked = dialog.pick_folder().await.map(|h| h.path().to_path_buf());
            let _ = this.update(cx, |view, cx| {
                view.is_dialog_open = false;
                if let Some(dir) = picked {
                    match slot {
                        SlotId::A => view.folder_pick_a = Some(dir),
                        SlotId::B => view.folder_pick_b = Some(dir),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_folder_compare(&mut self, dir_a: PathBuf, dir_b: PathBuf, cx: &mut Context<Self>) {
        self.folder_modal_open = false;
        self.folder_pick_a = Some(dir_a.clone());
        self.folder_pick_b = Some(dir_b.clone());
        self.folder_panel_open = true;

        self.folder_scan_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.folder_scan_cancel = Arc::clone(&cancel);
        self.folder_scan_gen = self.folder_scan_gen.wrapping_add(1);
        let expected_gen = self.folder_scan_gen;

        let mut placeholder_session =
            FolderCompareSession::new(dir_a.clone(), dir_b.clone(), Vec::new());
        placeholder_session.scanning = true;
        self.folder_session = Some(placeholder_session);

        let threshold = self.settings.diff_threshold;
        let pdf_dpi = self.settings.pdf_dpi;
        cx.notify();

        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || {
            let entries = match folder_diff::pair_folders(&dir_a, &dir_b) {
                Ok(e) => e,
                Err(err) => {
                    let _ = tx.send_blocking(FolderScanMsg::Failed(err));
                    return;
                }
            };
            let pairs: Vec<(usize, PathBuf, PathBuf)> = entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| {
                    if e.status == FolderPairStatus::Pending {
                        Some((i, e.path_a.clone()?, e.path_b.clone()?))
                    } else {
                        None
                    }
                })
                .collect();

            if tx.send_blocking(FolderScanMsg::Paired(entries)).is_err() {
                return;
            }

            for (idx, pa, pb) in pairs {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let upd = folder_diff::evaluate_pair_entry(idx, &pa, &pb, threshold, pdf_dpi);
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                if tx.send_blocking(FolderScanMsg::Updated(upd)).is_err() {
                    return;
                }
            }
            let _ = tx.send_blocking(FolderScanMsg::Done);
        });

        cx.spawn(async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                let stop = this
                    .update(cx, |view, cx| {
                        if view.folder_scan_gen != expected_gen {
                            return true;
                        }
                        match msg {
                            FolderScanMsg::Paired(entries) => {
                                if let Some(ref mut session) = view.folder_session {
                                    let total_to_scan = entries
                                        .iter()
                                        .filter(|e| e.status == FolderPairStatus::Pending)
                                        .count();
                                    session.entries = entries;
                                    session.total_to_scan = total_to_scan;
                                    session.scanned_count = 0;
                                    session.scanning = total_to_scan > 0;
                                }
                                cx.notify();
                                false
                            }
                            FolderScanMsg::Updated(upd) => {
                                if let Some(ref mut session) = view.folder_session {
                                    if let Some(entry) = session.entries.get_mut(upd.index) {
                                        entry.status = upd.status;
                                        entry.diff_percent = upd.diff_percent;
                                        entry.diff_regions = upd.diff_regions;
                                        entry.diff_pixels = upd.diff_pixels;
                                        entry.error_msg = upd.error_msg;
                                    }
                                    session.scanned_count = session.scanned_count.saturating_add(1);
                                }
                                cx.notify();
                                false
                            }
                            FolderScanMsg::Done => {
                                let loc = view.loc();
                                let auto_pick = if let Some(ref mut session) = view.folder_session {
                                    session.scanning = false;
                                    let counts = session.counts();
                                    let msg = loc.folder_toast_done(counts.different, counts.total);
                                    let pick = if session.selected_index.is_none() {
                                        session.first_recommended_index()
                                    } else {
                                        None
                                    };
                                    Some((msg, pick))
                                } else {
                                    None
                                };
                                if let Some((toast_msg, pick)) = auto_pick {
                                    view.show_toast(toast_msg, false, cx);
                                    if let Some(idx) = pick {
                                        view.select_folder_entry(idx, cx);
                                    }
                                }
                                cx.notify();
                                true
                            }
                            FolderScanMsg::Failed(err) => {
                                if let Some(ref mut session) = view.folder_session {
                                    session.scanning = false;
                                }
                                view.show_toast(err, true, cx);
                                cx.notify();
                                true
                            }
                        }
                    })
                    .unwrap_or(true);
                if stop {
                    break;
                }
            }
        })
        .detach();
    }

    fn select_folder_entry(&mut self, idx: usize, cx: &mut Context<Self>) {
        let (path_a, path_b) = {
            let Some(ref mut session) = self.folder_session else {
                return;
            };
            let Some(entry) = session.entries.get(idx) else {
                return;
            };
            session.selected_index = Some(idx);
            (entry.path_a.clone(), entry.path_b.clone())
        };

        self.pdf_sync.reset();
        self.offset_b = (0, 0);
        self.active_region = None;

        match (path_a, path_b) {
            (Some(pa), Some(pb)) => {
                self.load_pair(pa, pb, cx);
            }
            (Some(pa), None) => {
                self.load_gen_b = self.load_gen_b.wrapping_add(1);
                self.is_loading_b = false;
                self.doc_b = None;
                self.render_b = None;
                self.analysis = None;
                self.render_red_blue = None;
                self.render_heatmap = None;
                self.render_minimap = None;
                self.region_thumbs.clear();
                self.checklist.reset(0);
                self.load_single_slot(SlotId::A, pa, cx);
            }
            (None, Some(pb)) => {
                self.load_gen_a = self.load_gen_a.wrapping_add(1);
                self.is_loading_a = false;
                self.doc_a = None;
                self.render_a = None;
                self.analysis = None;
                self.render_red_blue = None;
                self.render_heatmap = None;
                self.render_minimap = None;
                self.region_thumbs.clear();
                self.checklist.reset(0);
                self.load_single_slot(SlotId::B, pb, cx);
            }
            (None, None) => {}
        }
        cx.notify();
    }

    fn step_folder_pair(&mut self, delta: isize, cx: &mut Context<Self>) {
        let next = self
            .folder_session
            .as_ref()
            .and_then(|s| s.step_filtered(delta));
        if let Some(idx) = next {
            self.select_folder_entry(idx, cx);
        }
    }

    fn toggle_folder_entry_reviewed(&mut self, idx: usize, cx: &mut Context<Self>) {
        if let Some(ref mut session) = self.folder_session
            && let Some(entry) = session.entries.get_mut(idx)
        {
            entry.reviewed = !entry.reviewed;
            cx.notify();
        }
    }

    fn toggle_folder_filter_diff_only(&mut self, cx: &mut Context<Self>) {
        if let Some(ref mut session) = self.folder_session {
            session.filter_diff_only = !session.filter_diff_only;
            cx.notify();
        }
    }

    fn close_folder_session(&mut self, cx: &mut Context<Self>) {
        self.folder_scan_cancel.store(true, Ordering::Relaxed);
        self.folder_session = None;
        self.folder_panel_open = false;
        cx.notify();
    }

    // =========================================================================
    // v0.3.0: Command Palette (Ctrl+K)
    // =========================================================================
    fn toggle_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_dialog_open || self.is_update_modal_open() || self.folder_modal_open {
            return;
        }
        if self.palette.open {
            self.close_command_palette(window, cx);
        } else {
            self.sendto_registered = sendto::is_registered();
            self.palette.open(window, cx);
            cx.notify();
        }
    }

    fn close_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.open {
            self.palette.close(&self.focus_handle, window, cx);
            cx.notify();
        }
    }

    fn build_palette_items(&self) -> Vec<PaletteItem<PaletteAction>> {
        let loc = self.loc();
        let is_ja = loc.lang.is_ja();
        let has_both = self.has_both();
        let can_html = self.can_export_html();
        let has_any = self.has_any() || self.folder_session.is_some();

        let (sendto_title, sendto_sub) = if self.sendto_registered {
            (
                loc.sendto_unregister_title().to_string(),
                loc.sendto_unregister_sub().to_string(),
            )
        } else {
            (
                loc.sendto_register_title().to_string(),
                loc.sendto_register_sub().to_string(),
            )
        };

        vec![
            PaletteItem {
                action: PaletteAction::OpenA,
                title: loc.open_a().to_string(),
                subtitle: Some(loc.dialog_open_title_a().to_string()),
                shortcut: Some("Ctrl+O"),
                keywords: "open file base a image pdf 開く 比較元 ファイル".into(),
                enabled: true,
            },
            PaletteItem {
                action: PaletteAction::OpenB,
                title: loc.open_b().to_string(),
                subtitle: Some(loc.dialog_open_title_b().to_string()),
                shortcut: None,
                keywords: "open file revised b image pdf 開く 比較先 ファイル".into(),
                enabled: true,
            },
            PaletteItem {
                action: PaletteAction::TrySample,
                title: loc.try_sample_btn().to_string(),
                subtitle: Some(loc.try_sample_tip().to_string()),
                shortcut: None,
                keywords: "sample demo try drawing blueprint サンプル 図面 試す デモ".into(),
                enabled: true,
            },
            PaletteItem {
                action: PaletteAction::OpenFolderCompare,
                title: loc.folder_modal_title().to_string(),
                subtitle: Some(loc.folder_modal_desc().to_string()),
                shortcut: Some("Ctrl+Shift+F"),
                keywords: "folder batch directory compare フォルダ 一括 丸ごと 比較".into(),
                enabled: true,
            },
            PaletteItem {
                action: PaletteAction::ExportHtmlReport,
                title: loc.dialog_save_html_title().to_string(),
                subtitle: Some(loc.export_html_tip().to_string()),
                shortcut: Some("Ctrl+Shift+E"),
                keywords: "html report pdf print export レポート 書き出し 印刷".into(),
                enabled: can_html,
            },
            PaletteItem {
                action: PaletteAction::SavePng,
                title: loc.dialog_save_png_title().to_string(),
                subtitle: Some(loc.export_png_tip().to_string()),
                shortcut: Some("Ctrl+S"),
                keywords: "png save export image 保存 書き出し".into(),
                enabled: has_both,
            },
            PaletteItem {
                action: PaletteAction::CopyDiff,
                title: loc.copy_img_tip().to_string(),
                subtitle: None,
                shortcut: Some("Ctrl+C"),
                keywords: "copy clipboard image コピー クリップボード".into(),
                enabled: has_both,
            },
            PaletteItem {
                action: PaletteAction::PasteClipboard,
                title: if is_ja {
                    "クリップボードから貼り付け比較".into()
                } else {
                    "Paste Image from Clipboard".into()
                },
                subtitle: Some(loc.drop_paste_hint().to_string()),
                shortcut: Some("Ctrl+V"),
                keywords: "paste clipboard screenshot 貼り付け クリップボード".into(),
                enabled: true,
            },
            PaletteItem {
                action: PaletteAction::AutoAlign,
                title: if is_ja {
                    "自動位置合わせを実行".into()
                } else {
                    "Run Auto-Align".into()
                },
                subtitle: Some(loc.auto_align_tip().to_string()),
                shortcut: Some("A"),
                keywords: "auto align offset shift 自動 位置合わせ 整列 ズレ".into(),
                enabled: has_both,
            },
            PaletteItem {
                action: PaletteAction::SwapAB,
                title: loc.swap_tip().to_string(),
                subtitle: None,
                shortcut: Some("S"),
                keywords: "swap reverse a b 入れ替え 入替".into(),
                enabled: self.has_any(),
            },
            PaletteItem {
                action: PaletteAction::ModeRedBlue,
                title: format!(
                    "{}: {}",
                    if is_ja { "比較モード" } else { "Mode" },
                    loc.mode_red_blue()
                ),
                subtitle: None,
                shortcut: Some("1"),
                keywords: "mode red blue overlay diff 赤青 重ね オーバーレイ".into(),
                enabled: true,
            },
            PaletteItem {
                action: PaletteAction::ModeSwipe,
                title: format!(
                    "{}: {}",
                    if is_ja { "比較モード" } else { "Mode" },
                    loc.mode_swipe()
                ),
                subtitle: None,
                shortcut: Some("2"),
                keywords: "mode swipe split slider スワイプ 分割".into(),
                enabled: true,
            },
            PaletteItem {
                action: PaletteAction::ModeSideBySide,
                title: format!(
                    "{}: {}",
                    if is_ja { "比較モード" } else { "Mode" },
                    loc.mode_side_by_side()
                ),
                subtitle: None,
                shortcut: Some("3"),
                keywords: "mode side by side 並べて 並列".into(),
                enabled: true,
            },
            PaletteItem {
                action: PaletteAction::ModeBlink,
                title: format!(
                    "{}: {}",
                    if is_ja { "比較モード" } else { "Mode" },
                    loc.mode_blink()
                ),
                subtitle: None,
                shortcut: Some("4"),
                keywords: "mode blink flicker toggle ブリンク 点滅".into(),
                enabled: true,
            },
            PaletteItem {
                action: PaletteAction::ModeHeatmap,
                title: format!(
                    "{}: {}",
                    if is_ja { "比較モード" } else { "Mode" },
                    loc.mode_heatmap()
                ),
                subtitle: None,
                shortcut: Some("5"),
                keywords: "mode heatmap thermal ヒートマップ 強度".into(),
                enabled: true,
            },
            PaletteItem {
                action: PaletteAction::ToggleLoupe,
                title: loc.loupe_tip().to_string(),
                subtitle: None,
                shortcut: Some("L"),
                keywords: "loupe magnifier zoom 3.5x ルーペ 拡大鏡".into(),
                enabled: has_both,
            },
            PaletteItem {
                action: PaletteAction::ToggleChecklist,
                title: loc.checklist_tip().to_string(),
                subtitle: None,
                shortcut: Some("D"),
                keywords: "checklist diff list panel チェックリスト 一覧".into(),
                enabled: has_both,
            },
            PaletteItem {
                action: PaletteAction::ToggleMinimap,
                title: loc.minimap_tip().to_string(),
                subtitle: None,
                shortcut: Some("M"),
                keywords: "minimap overview map ミニマップ 全体図".into(),
                enabled: has_both,
            },
            PaletteItem {
                action: PaletteAction::ToggleBoxes,
                title: loc.boxes_tip().to_string(),
                subtitle: None,
                shortcut: Some("B"),
                keywords: "boxes highlight frames 枠 ハイライト".into(),
                enabled: has_both,
            },
            PaletteItem {
                action: PaletteAction::ToggleTheme,
                title: if is_ja {
                    "テーマ切替 (Dark / Light)".into()
                } else {
                    "Switch Theme (Dark / Light)".into()
                },
                subtitle: Some(
                    if self.theme().is_dark {
                        loc.theme_tip_to_light()
                    } else {
                        loc.theme_tip_to_dark()
                    }
                    .to_string(),
                ),
                shortcut: None,
                keywords: "theme dark light appearance color テーマ ダーク ライト 外観".into(),
                enabled: true,
            },
            PaletteItem {
                action: PaletteAction::ToggleLanguage,
                title: if is_ja {
                    "言語切替 (日本語 / English)".into()
                } else {
                    "Switch Language (Japanese / English)".into()
                },
                subtitle: Some(loc.lang_tip().to_string()),
                shortcut: None,
                keywords: "language locale ja en japanese english 言語 日本語 英語".into(),
                enabled: true,
            },
            PaletteItem {
                action: PaletteAction::ToggleSendTo,
                title: sendto_title,
                subtitle: Some(sendto_sub),
                shortcut: None,
                keywords: "sendto explorer shell context menu shortcut 送る 右クリック 登録 解除"
                    .into(),
                enabled: true,
            },
            #[cfg(not(feature = "offline"))]
            PaletteItem {
                action: PaletteAction::CheckUpdates,
                title: loc.update_tip().to_string(),
                subtitle: Some(format!("KasaneDiff v{CURRENT_VERSION}")),
                shortcut: None,
                keywords: "update version release check アップデート 更新 確認".into(),
                enabled: true,
            },
            PaletteItem {
                action: PaletteAction::ClearWorkspace,
                title: if is_ja {
                    "比較をクリアして初期画面へ".into()
                } else {
                    "Clear Workspace".into()
                },
                subtitle: None,
                shortcut: None,
                keywords: "clear reset empty クリア リセット 初期".into(),
                enabled: has_any,
            },
        ]
    }

    fn execute_selected_palette_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.palette.open {
            return;
        }
        let items = self.build_palette_items();
        let filtered = filter_items(&items, self.palette.query(cx));
        if filtered.is_empty() {
            return;
        }
        let pos = self.palette.selected_index.min(filtered.len() - 1);
        let item = &items[filtered[pos]];
        if item.enabled {
            let action = item.action;
            self.execute_palette_action(action, window, cx);
        }
    }

    fn execute_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_command_palette(window, cx);
        match action {
            PaletteAction::OpenA => self.open_slot_dialog(SlotId::A, cx),
            PaletteAction::OpenB => self.open_slot_dialog(SlotId::B, cx),
            PaletteAction::TrySample => self.load_sample_pair(cx),
            PaletteAction::OpenFolderCompare => self.open_folder_modal(cx),
            PaletteAction::ExportHtmlReport => self.export_html_report_dialog(cx),
            PaletteAction::SavePng => self.save_diff_png_dialog(cx),
            PaletteAction::CopyDiff => self.copy_diff_to_clipboard(cx),
            PaletteAction::PasteClipboard => self.paste_from_clipboard(None, cx),
            PaletteAction::AutoAlign => self.run_auto_align(cx),
            PaletteAction::SwapAB => self.swap_slots(cx),
            PaletteAction::ModeRedBlue => self.set_mode(DiffMode::RedBlue, cx),
            PaletteAction::ModeSwipe => self.set_mode(DiffMode::Swipe, cx),
            PaletteAction::ModeSideBySide => self.set_mode(DiffMode::SideBySide, cx),
            PaletteAction::ModeBlink => self.set_mode(DiffMode::Blink, cx),
            PaletteAction::ModeHeatmap => self.set_mode(DiffMode::Heatmap, cx),
            PaletteAction::ToggleLoupe => self.toggle_loupe(cx),
            PaletteAction::ToggleChecklist => self.toggle_checklist(cx),
            PaletteAction::ToggleMinimap => self.toggle_minimap(cx),
            PaletteAction::ToggleBoxes => self.toggle_boxes(cx),
            PaletteAction::ToggleTheme => self.toggle_theme(cx),
            PaletteAction::ToggleLanguage => self.toggle_language(window, cx),
            PaletteAction::ToggleSendTo => self.toggle_sendto(cx),
            #[cfg(not(feature = "offline"))]
            PaletteAction::CheckUpdates => self.open_update_modal(cx),
            PaletteAction::ClearWorkspace => self.clear_workspace(cx),
        }
    }

    fn on_palette_select_prev(
        &mut self,
        _: &PaletteSelectPrev,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.palette.open {
            return;
        }
        let items = self.build_palette_items();
        let len = filter_items(&items, self.palette.query(cx)).len();
        self.palette.move_selection(-1, len);
        cx.notify();
    }

    fn on_palette_select_next(
        &mut self,
        _: &PaletteSelectNext,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.palette.open {
            return;
        }
        let items = self.build_palette_items();
        let len = filter_items(&items, self.palette.query(cx)).len();
        self.palette.move_selection(1, len);
        cx.notify();
    }

    // =========================================================================
    // Theme & Language & Updater
    // =========================================================================
    fn toggle_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.loc().lang.toggled_setting();
        self.settings.language = next;
        save_settings(&self.settings);
        let loc = self.loc();
        window.set_window_title(loc.window_title());
        self.palette.set_placeholder(loc.palette_placeholder(), cx);
        cx.notify();
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.settings.theme = match self.settings.theme {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        };
        save_settings(&self.settings);
        self.palette.set_theme(self.theme(), cx);
        cx.notify();
    }

    #[cfg(not(feature = "offline"))]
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

    #[cfg(not(feature = "offline"))]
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

    #[cfg(not(feature = "offline"))]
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

    #[cfg(not(feature = "offline"))]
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

    fn on_canvas_right_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        if self.is_modal_blocking() || !self.has_both() {
            return;
        }
        self.loupe_hold = true;
        self.canvas
            .update_hover_pos(ev.position, self.canvas_size(), self.mode);
        cx.notify();
    }

    fn on_root_right_mouse_up(
        &mut self,
        _ev: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.loupe_hold {
            self.loupe_hold = false;
            cx.notify();
        }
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
        if self.is_dragging_fade {
            self.update_fade_from_mouse_x(ev.position.x, false, cx);
            return;
        }
        if self.is_dragging_minimap {
            self.navigate_minimap_from_mouse(ev.position, false, cx);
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
                if self.has_both() && (self.mode == DiffMode::SideBySide || self.loupe_active()) {
                    let over_minimap = self.settings.show_minimap
                        && self.minimap_bounds.get().is_some_and(|mb| {
                            let mx = f32::from(ev.position.x);
                            let my = f32::from(ev.position.y);
                            let x0 = f32::from(mb.origin.x) - 8.0;
                            let y0 = f32::from(mb.origin.y) - 28.0;
                            let x1 = f32::from(mb.origin.x) + f32::from(mb.size.width) + 8.0;
                            let y1 = f32::from(mb.origin.y) + f32::from(mb.size.height) + 8.0;
                            mx >= x0 && mx <= x1 && my >= y0 && my <= y1
                        });
                    let prev_img = self.canvas.hover_img_pos;
                    let prev_scr = self.canvas.hover_screen_pos;
                    if over_minimap {
                        self.canvas.hover_img_pos = None;
                        self.canvas.hover_screen_pos = None;
                    } else {
                        self.canvas
                            .update_hover_pos(ev.position, self.canvas_size(), self.mode);
                    }
                    if self.canvas.hover_img_pos != prev_img
                        || self.canvas.hover_screen_pos != prev_scr
                    {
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
        let mut changed = false;
        if self.is_dragging_fade {
            self.is_dragging_fade = false;
            save_settings(&self.settings);
            changed = true;
        }
        if self.is_dragging_minimap {
            self.is_dragging_minimap = false;
            changed = true;
        }
        if self.canvas.drag_kind != CompareDragKind::None {
            self.canvas.drag_kind = CompareDragKind::None;
            self.canvas.last_mouse = None;
            changed = true;
        }
        if changed {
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;

        if key.eq_ignore_ascii_case("escape") {
            if self.palette.open {
                self.close_command_palette(window, cx);
            } else if self.folder_modal_open && !self.is_dialog_open {
                self.folder_modal_open = false;
                cx.notify();
            } else if self.close_update_modal_if_allowed() {
                cx.notify();
            } else if self.loupe_enabled {
                self.loupe_enabled = false;
                cx.notify();
            }
            return;
        }

        if self.is_modal_blocking() {
            return;
        }

        if mods.control {
            if mods.shift {
                match key {
                    "a" | "A" => self.paste_from_clipboard(Some(SlotId::A), cx),
                    "b" | "B" => self.paste_from_clipboard(Some(SlotId::B), cx),
                    "f" | "F" => self.open_folder_modal(cx),
                    "e" | "E" => self.export_html_report_dialog(cx),
                    _ => {}
                }
                return;
            }
            match key {
                "o" | "O" => {
                    let slot = if self.doc_a.is_none() || self.doc_b.is_some() {
                        SlotId::A
                    } else {
                        SlotId::B
                    };
                    self.open_slot_dialog(slot, cx);
                }
                "s" | "S" => self.save_diff_png_dialog(cx),
                "c" | "C" => self.copy_diff_to_clipboard(cx),
                "v" | "V" => self.paste_from_clipboard(None, cx),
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
            "a" | "A" => self.run_auto_align(cx),
            "l" | "L" => {
                if mods.shift {
                    self.cycle_loupe_mode(cx);
                } else {
                    self.toggle_loupe(cx);
                }
            }
            "d" | "D" => self.toggle_checklist(cx),
            "m" | "M" => self.toggle_minimap(cx),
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
            "[" => self.step_folder_pair(-1, cx),
            "]" => self.step_folder_pair(1, cx),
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
        let can_html = self.can_export_html();
        let has_folder = self.folder_session.is_some();

        let label_a = self
            .doc_a
            .as_ref()
            .map(|d| format!("A: {}", truncate_chars(&d.display_name, 10)))
            .unwrap_or_else(|| loc.open_a().to_string());
        let label_b = self
            .doc_b
            .as_ref()
            .map(|d| format!("B: {}", truncate_chars(&d.display_name, 10)))
            .unwrap_or_else(|| loc.open_b().to_string());

        let swap_tip: SharedString = loc.swap_tip().into();
        let paste_a_tip: SharedString = loc.paste_a_tip().into();
        let paste_b_tip: SharedString = loc.paste_b_tip().into();
        let folder_tip: SharedString = loc.folder_tip().into();
        let export_tip: SharedString = loc.export_png_tip().into();
        let html_tip: SharedString = loc.export_html_tip().into();
        let copy_tip: SharedString = loc.copy_img_tip().into();
        let lang_tip: SharedString = loc.lang_tip().into();
        let palette_tip: SharedString = loc.palette_tip().into();
        let theme_tip: SharedString = if t.is_dark {
            loc.theme_tip_to_light().into()
        } else {
            loc.theme_tip_to_dark().into()
        };
        #[cfg(not(feature = "offline"))]
        let has_update = self.update_available.is_some();
        #[cfg(not(feature = "offline"))]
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
            // Left: File A / Paste A / Swap / File B / Paste B
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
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
                            .id("btn-paste-a")
                            .h(px(28.0))
                            .px(px(6.0))
                            .rounded(px(6.0))
                            .bg(t.bg_control)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.bg_control_hover).border_color(t.slot_a))
                            .tooltip(move |_, cx| SimpleTooltip::build(paste_a_tip.clone(), t, cx))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.paste_from_clipboard(Some(SlotId::A), cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(t.text_secondary)
                                    .child(loc.paste_btn()),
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
                    )
                    .child(
                        div()
                            .id("btn-paste-b")
                            .h(px(28.0))
                            .px(px(6.0))
                            .rounded(px(6.0))
                            .bg(t.bg_control)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.bg_control_hover).border_color(t.slot_b))
                            .tooltip(move |_, cx| SimpleTooltip::build(paste_b_tip.clone(), t, cx))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.paste_from_clipboard(Some(SlotId::B), cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(t.text_secondary)
                                    .child(loc.paste_btn()),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-folder-compare")
                            .h(px(28.0))
                            .px(px(7.0))
                            .rounded(px(6.0))
                            .bg(if has_folder && self.folder_panel_open {
                                t.accent
                            } else {
                                t.bg_control
                            })
                            .border_1()
                            .border_color(if has_folder { t.accent } else { t.border })
                            .flex()
                            .items_center()
                            .cursor(CursorStyle::PointingHand)
                            .when(!(has_folder && self.folder_panel_open), |el| {
                                el.hover(move |s| s.bg(t.bg_control_hover).border_color(t.accent))
                            })
                            .tooltip(move |_, cx| SimpleTooltip::build(folder_tip.clone(), t, cx))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_or_open_folder_compare(cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(if has_folder && self.folder_panel_open {
                                        t.accent_text
                                    } else {
                                        t.text_primary
                                    })
                                    .child(loc.folder_btn()),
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
            // Right: Export PNG / HTML / Copy / Lang / Theme / Updater / Command Palette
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
                            .px(px(7.0))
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
                                    .text_size(px(11.0))
                                    .text_color(if has_both { t.text_primary } else { t.text_muted })
                                    .child(loc.export_png_short()),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-export-html")
                            .h(px(28.0))
                            .px(px(7.0))
                            .rounded(px(6.0))
                            .bg(t.bg_control)
                            .border_1()
                            .border_color(if can_html { t.accent_border } else { t.border })
                            .flex()
                            .items_center()
                            .tooltip(move |_, cx| SimpleTooltip::build(html_tip.clone(), t, cx))
                            .when(can_html, |el| {
                                el.cursor(CursorStyle::PointingHand)
                                    .hover(move |s| s.bg(t.bg_control_hover).border_color(t.accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.export_html_report_dialog(cx);
                                    }))
                            })
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(if can_html { t.accent } else { t.text_muted })
                                    .child(loc.export_html_btn()),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-copy-dib")
                            .h(px(28.0))
                            .px(px(7.0))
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
                                    .text_size(px(11.0))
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
                    .children({
                        #[cfg(not(feature = "offline"))]
                        {
                            Some(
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
                                    .tooltip(move |_, cx| {
                                        SimpleTooltip::build(update_tip.clone(), t, cx)
                                    })
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.open_update_modal(cx)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(t.text_primary)
                                            .child("↻"),
                                    )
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
                            )
                        }
                        #[cfg(feature = "offline")]
                        {
                            Option::<gpui::Div>::None
                        }
                    })
                    .child(
                        div()
                            .id("btn-palette")
                            .h(px(28.0))
                            .px(px(7.0))
                            .rounded(px(6.0))
                            .bg(if self.palette.open { t.accent } else { t.bg_control })
                            .border_1()
                            .border_color(if self.palette.open { t.accent } else { t.border })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.bg_control_hover).border_color(t.accent))
                            .tooltip(move |_, cx| SimpleTooltip::build(palette_tip.clone(), t, cx))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_command_palette(window, cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(if self.palette.open {
                                        t.accent_text
                                    } else {
                                        t.accent
                                    })
                                    .child(">_"),
                            ),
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
        let align_tip: SharedString = loc.auto_align_tip().into();
        let loupe_tip: SharedString = loc.loupe_tip().into();
        let checklist_tip: SharedString = loc.checklist_tip().into();
        let minimap_tip: SharedString = loc.minimap_tip().into();
        let loupe_on = self.loupe_active();
        let (checked_cnt, total_cnt) = self.checklist.progress();
        let checklist_lbl = if has_both && total_cnt > 0 {
            format!("{} {checked_cnt}/{total_cnt}", loc.checklist_btn())
        } else {
            loc.checklist_btn().to_string()
        };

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
            .gap(px(6.0))
            // Left: Zoom controls + Loupe toggle + Blink auto pill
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
                            .min_w(px(36.0))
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
                    .child(
                        mini_btn("btn-loupe", loc.loupe_label(), loupe_on, t)
                            .tooltip(move |_, cx| SimpleTooltip::build(loupe_tip.clone(), t, cx))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_loupe(cx))),
                    )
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
            // Right: Auto-Align + B 1px offset nudge + Checklist & Minimap toggles
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .flex_shrink_0()
                    .child(
                        mini_btn(
                            "btn-auto-align",
                            if self.is_aligning {
                                loc.auto_align_busy()
                            } else {
                                loc.auto_align_label()
                            },
                            self.is_aligning,
                            t,
                        )
                        .mr(px(3.0))
                        .tooltip(move |_, cx| SimpleTooltip::build(align_tip.clone(), t, cx))
                        .on_click(cx.listener(|this, _, _, cx| this.run_auto_align(cx))),
                    )
                    .child(
                        div()
                            .mr(px(2.0))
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
                    )
                    .child(
                        mini_btn(
                            "btn-checklist-toggle",
                            checklist_lbl,
                            has_both && self.settings.show_checklist,
                            t,
                        )
                        .ml(px(4.0))
                        .tooltip(move |_, cx| SimpleTooltip::build(checklist_tip.clone(), t, cx))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_checklist(cx))),
                    )
                    .child(
                        mini_btn(
                            "btn-minimap-toggle",
                            loc.minimap_btn(),
                            has_both && self.settings.show_minimap,
                            t,
                        )
                        .tooltip(move |_, cx| SimpleTooltip::build(minimap_tip.clone(), t, cx))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_minimap(cx))),
                    ),
            )
    }

    fn render_overlay_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let show_overlay = self.mode == DiffMode::RedBlue;
        let show_loupe = self.loupe_active();
        if !self.has_both() || (!show_overlay && !show_loupe) {
            return None;
        }
        let t = self.theme();
        let loc = self.loc();
        let fade = self.settings.match_fade;
        let fade_ratio = (fade as f32 / 100.0).clamp(0.0, 1.0);
        let fade_tip: SharedString = loc.fade_tip().into();
        let slider_bounds = Rc::clone(&self.fade_slider_bounds);

        let loupe_items: [(LoupeMode, &'static str, &'static str); 3] = [
            (LoupeMode::Overlay, "loupe-src-overlay", loc.loupe_mode_overlay()),
            (LoupeMode::ImageB, "loupe-src-b", loc.loupe_mode_b()),
            (LoupeMode::ImageA, "loupe-src-a", loc.loupe_mode_a()),
        ];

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
                .gap(px(10.0))
                // Left: Match Fade slider (0%..100%) when in RedBlue overlay mode
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .flex_shrink_0()
                        .when(show_overlay, |el| {
                            el.child(
                                div()
                                    .id("lbl-fade")
                                    .text_size(px(11.0))
                                    .text_color(t.text_muted)
                                    .tooltip(move |_, cx| {
                                        SimpleTooltip::build(fade_tip.clone(), t, cx)
                                    })
                                    .child(loc.fade_label()),
                            )
                            .child(
                                div()
                                    .id("fade-slider-track")
                                    .relative()
                                    .w(px(110.0))
                                    .h(px(20.0))
                                    .flex()
                                    .items_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                                            this.is_dragging_fade = true;
                                            this.update_fade_from_mouse_x(ev.position.x, false, cx);
                                        }),
                                    )
                                    .child(
                                        canvas(
                                            move |bounds, _, _| {
                                                slider_bounds.set(Some(bounds));
                                            },
                                            move |bounds, (), window, _| {
                                                let bx = f32::from(bounds.origin.x);
                                                let by = f32::from(bounds.origin.y);
                                                let bw = f32::from(bounds.size.width).max(1.0);
                                                let mid_y = by + f32::from(bounds.size.height) * 0.5;
                                                let track_h = 5.0;
                                                let fill_w = (bw * fade_ratio).clamp(0.0, bw);
                                                window.paint_quad(quad(
                                                    Bounds::new(
                                                        point(px(bx), px(mid_y - track_h * 0.5)),
                                                        size(px(bw), px(track_h)),
                                                    ),
                                                    px(2.5),
                                                    t.bg_control,
                                                    px(1.0),
                                                    t.border_strong,
                                                    BorderStyle::Solid,
                                                ));
                                                if fill_w > 1.0 {
                                                    window.paint_quad(quad(
                                                        Bounds::new(
                                                            point(px(bx), px(mid_y - track_h * 0.5)),
                                                            size(px(fill_w), px(track_h)),
                                                        ),
                                                        px(2.5),
                                                        t.accent,
                                                        px(0.0),
                                                        rgba(0x00000000),
                                                        BorderStyle::Solid,
                                                    ));
                                                }
                                                let thumb_x = (bx + fill_w).clamp(bx + 5.0, bx + bw - 5.0);
                                                window.paint_quad(quad(
                                                    Bounds::new(
                                                        point(px(thumb_x - 6.0), px(mid_y - 6.0)),
                                                        size(px(12.0), px(12.0)),
                                                    ),
                                                    px(6.0),
                                                    rgb(0xf8fafc),
                                                    px(2.0),
                                                    t.accent,
                                                    BorderStyle::Solid,
                                                ));
                                            },
                                        )
                                        .w_full()
                                        .h_full(),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w(px(32.0))
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child(format!("{fade}%")),
                            )
                            .child(
                                mini_btn("btn-fade-0", "0%", fade == 0, t).on_click(cx.listener(
                                    |this, _, _, cx| this.set_match_fade(0, true, cx),
                                )),
                            )
                            .child(
                                mini_btn("btn-fade-100", "100%", fade == 100, t).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.set_match_fade(100, true, cx);
                                    }),
                                ),
                            )
                        }),
                )
                // Center: 3 Color Palette Presets (Red/Cyan, Magenta/Cyan, Orange/Blue)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .flex_shrink_0()
                        .when(show_overlay, |el| {
                            el.child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(t.text_muted)
                                    .child(loc.palette_label()),
                            )
                            .children(OverlayPalette::ALL.into_iter().map(|pal| {
                                let active = self.settings.overlay_palette == pal;
                                let (hex_a, hex_b) = pal.swatch_hex();
                                let id = match pal {
                                    OverlayPalette::RedCyan => "btn-pal-red-cyan",
                                    OverlayPalette::MagentaCyan => "btn-pal-magenta-cyan",
                                    OverlayPalette::OrangeBlue => "btn-pal-orange-blue",
                                };
                                div()
                                    .id(id)
                                    .h(px(22.0))
                                    .px(px(7.0))
                                    .rounded(px(4.0))
                                    .bg(if active { t.accent } else { t.bg_control })
                                    .border_1()
                                    .border_color(if active { t.accent } else { t.border })
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .when(!active, |btn| {
                                        btn.hover(move |s| {
                                            s.bg(t.bg_control_hover).border_color(t.accent)
                                        })
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_overlay_palette(pal, cx);
                                    }))
                                    .child(div().w(px(7.0)).h(px(7.0)).rounded(px(4.0)).bg(rgb(hex_a)))
                                    .child(div().w(px(7.0)).h(px(7.0)).rounded(px(4.0)).bg(rgb(hex_b)))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .font_weight(if active {
                                                gpui::FontWeight::SEMIBOLD
                                            } else {
                                                gpui::FontWeight::MEDIUM
                                            })
                                            .text_color(if active {
                                                t.accent_text
                                            } else {
                                                t.text_primary
                                            })
                                            .child(loc.palette_name(pal)),
                                    )
                            }))
                        }),
                )
                // Right: Loupe source selector (Overlay / Peek B / Peek A)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(3.0))
                        .flex_shrink_0()
                        .when(show_loupe, |el| {
                            el.child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.accent)
                                    .child(format!("{}:", loc.loupe_label())),
                            )
                            .children(loupe_items.into_iter().map(
                                |(lm, id, lbl)| {
                                    let active = self.settings.loupe_mode == lm;
                                    mini_btn(id, lbl, active, t).on_click(cx.listener(
                                        move |this, _, _, cx| this.set_loupe_mode(lm, cx),
                                    ))
                                },
                            ))
                        }),
                ),
        )
    }

    fn render_checklist_panel(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.has_both() || !self.settings.show_checklist {
            return None;
        }
        let t = self.theme();
        let loc = self.loc();
        let regions = self
            .analysis
            .as_ref()
            .map(|a| a.regions.clone())
            .unwrap_or_default();
        let (done, total) = self.checklist.progress();
        let pct = if total == 0 {
            1.0
        } else {
            (done as f32 / total as f32).clamp(0.0, 1.0)
        };
        let check_tip: SharedString = loc.checklist_checked_tip().into();

        Some(
            div()
                .id("diff-checklist-panel")
                .w(px(248.0))
                .h_full()
                .flex_shrink_0()
                .bg(t.bg_toolbar)
                .border_l_1()
                .border_color(t.border)
                .flex()
                .flex_col()
                .overflow_hidden()
                // Header
                .child(
                    div()
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .border_b_1()
                        .border_color(t.border)
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.text_primary)
                                                .child(loc.checklist_title()),
                                        )
                                        .child(
                                            div()
                                                .px(px(6.0))
                                                .py(px(1.0))
                                                .rounded(px(9.0))
                                                .bg(t.bg_control)
                                                .border_1()
                                                .border_color(if total > 0 && done == total {
                                                    t.success
                                                } else {
                                                    t.border
                                                })
                                                .text_size(px(10.5))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(if total > 0 && done == total {
                                                    t.success
                                                } else {
                                                    t.text_secondary
                                                })
                                                .child(format!("{done} / {total}")),
                                        ),
                                )
                                .child(mini_btn("btn-checklist-close", "✕", false, t).on_click(
                                    cx.listener(|this, _, _, cx| this.toggle_checklist(cx)),
                                )),
                        )
                        // Thin progress bar
                        .child(
                            div()
                                .w_full()
                                .h(px(4.0))
                                .rounded(px(2.0))
                                .bg(t.bg_control)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(pct))
                                        .bg(if total > 0 && done == total {
                                            t.success
                                        } else {
                                            t.accent
                                        }),
                                ),
                        ),
                )
                // Scrollable items list
                .child(
                    div()
                        .id("diff-checklist-scroll")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scroll()
                        .p(px(8.0))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .when(regions.is_empty(), |el| {
                            el.child(
                                div()
                                    .py(px(20.0))
                                    .px(px(10.0))
                                    .rounded(px(8.0))
                                    .bg(t.bg_subbar)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(16.0))
                                            .text_color(t.success)
                                            .child("✓"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(t.text_secondary)
                                            .child(loc.checklist_empty()),
                                    ),
                            )
                        })
                        .children(regions.into_iter().enumerate().map(|(idx, r)| {
                            let is_active = self.active_region == Some(idx);
                            let is_checked = self.checklist.is_checked(idx);
                            let thumb = self.region_thumbs.get(idx).cloned();
                            let tip_clone = check_tip.clone();
                            let bg_thumb = t.bg_canvas;

                            div()
                                .id(("diff-item", idx))
                                .w_full()
                                .p(px(6.0))
                                .rounded(px(7.0))
                                .bg(if is_active {
                                    t.bg_control_hover
                                } else {
                                    t.bg_card
                                })
                                .border_1()
                                .border_color(if is_active {
                                    t.accent
                                } else if is_checked {
                                    t.success
                                } else {
                                    t.border
                                })
                                .flex()
                                .items_center()
                                .gap(px(7.0))
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| s.border_color(t.accent))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.jump_to_region_index(idx, cx);
                                }))
                                // Cropped thumbnail preview
                                .child(
                                    div()
                                        .w(px(58.0))
                                        .h(px(40.0))
                                        .flex_shrink_0()
                                        .rounded(px(4.0))
                                        .bg(t.bg_canvas)
                                        .border_1()
                                        .border_color(t.border)
                                        .overflow_hidden()
                                        .child(
                                            canvas(
                                                |_, _, _| {},
                                                move |bounds, (), window, _| {
                                                    window.paint_quad(fill(bounds, bg_thumb));
                                                    if let Some((ref tex, tw, th)) = thumb {
                                                        let bw = f32::from(bounds.size.width).max(1.0);
                                                        let bh = f32::from(bounds.size.height).max(1.0);
                                                        let scale = (bw / tw as f32).min(bh / th as f32);
                                                        let dw = tw as f32 * scale;
                                                        let dh = th as f32 * scale;
                                                        let dx = f32::from(bounds.origin.x) + (bw - dw) * 0.5;
                                                        let dy = f32::from(bounds.origin.y) + (bh - dh) * 0.5;
                                                        let dest = Bounds::new(
                                                            point(px(dx), px(dy)),
                                                            size(px(dw), px(dh)),
                                                        );
                                                        let _ = window.paint_image(
                                                            bounds,
                                                            dest,
                                                            Corners::default(),
                                                            Arc::clone(tex),
                                                            0,
                                                            false,
                                                        );
                                                    }
                                                },
                                            )
                                            .w_full()
                                            .h_full(),
                                        ),
                                )
                                // Region metadata (#idx, size, pixel count)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(if is_checked {
                                                            t.text_muted
                                                        } else {
                                                            t.text_primary
                                                        })
                                                        .child(format!("#{}", idx + 1)),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .text_color(t.text_secondary)
                                                        .child(format!("{}×{}", r.w, r.h)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .text_color(t.text_muted)
                                                .child(format!(
                                                    "{} px  ({},{})",
                                                    r.diff_pixels, r.x, r.y
                                                )),
                                        ),
                                )
                                // Checked toggle button (stops propagation so row jump isn't triggered)
                                .child(
                                    div()
                                        .id(("diff-check", idx))
                                        .w(px(24.0))
                                        .h(px(24.0))
                                        .flex_shrink_0()
                                        .rounded(px(5.0))
                                        .bg(if is_checked {
                                            t.success
                                        } else {
                                            t.bg_control
                                        })
                                        .border_1()
                                        .border_color(if is_checked {
                                            t.success
                                        } else {
                                            t.border_strong
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor(CursorStyle::PointingHand)
                                        .tooltip(move |_, cx| {
                                            SimpleTooltip::build(tip_clone.clone(), t, cx)
                                        })
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.toggle_region_checked(idx, cx);
                                        }))
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(if is_checked {
                                                    rgb(0xffffff).into()
                                                } else {
                                                    t.text_muted
                                                })
                                                .child("✓"),
                                        ),
                                )
                        })),
                ),
        )
    }

    fn render_minimap_overlay(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.has_both() {
            return None;
        }
        let t = self.theme();
        let loc = self.loc();

        if !self.settings.show_minimap {
            return Some(
                div()
                    .id("minimap-collapsed-pill")
                    .absolute()
                    .bottom(px(10.0))
                    .right(px(10.0))
                    .occlude()
                    .px(px(9.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .bg(rgba(0x0f172ae0))
                    .border_1()
                    .border_color(t.border_strong)
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |s| s.border_color(t.accent))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_minimap(cx)))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(0xf8fafc))
                            .child(format!("▸ {}", loc.minimap_title())),
                    )
                    .into_any_element(),
            );
        }

        let csize = self.canvas_size();
        let cw = csize.0.max(1) as f32;
        let ch = csize.1.max(1) as f32;
        let max_w = 176.0f32;
        let max_h = 116.0f32;
        let aspect = cw / ch;
        let (map_w, map_h) = if aspect >= max_w / max_h {
            (max_w, (max_w / aspect).clamp(36.0, max_h))
        } else {
            ((max_h * aspect).clamp(48.0, max_w), max_h)
        };

        let tex = self.render_minimap.clone().or_else(|| self.render_a.clone());
        let regions = self
            .analysis
            .as_ref()
            .map(|a| a.regions.clone())
            .unwrap_or_default();
        let checked_flags: Vec<bool> = (0..regions.len())
            .map(|i| self.checklist.is_checked(i))
            .collect();
        let active_region = self.active_region;
        let vis = self.canvas.visible_image_rect(csize, self.mode);
        let mm_bounds = Rc::clone(&self.minimap_bounds);
        let accent = t.accent;
        let bg_canvas = t.bg_canvas;

        Some(
            div()
                .id("minimap-card")
                .absolute()
                .bottom(px(10.0))
                .right(px(10.0))
                .occlude()
                .p(px(5.0))
                .rounded(px(8.0))
                .bg(rgba(0x0f172ae6))
                .border_1()
                .border_color(t.border_strong)
                .flex()
                .flex_col()
                .gap(px(4.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                // Header strip
                .child(
                    div()
                        .w(px(map_w))
                        .h(px(18.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(10.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(0xe2e8f0))
                                .child(loc.minimap_title()),
                        )
                        .child(
                            div()
                                .id("btn-minimap-collapse")
                                .w(px(18.0))
                                .h(px(18.0))
                                .rounded(px(4.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(CursorStyle::PointingHand)
                                .hover(|s| s.bg(rgba(0x334155cc)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_minimap(cx);
                                }))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(rgb(0xcbd5e1))
                                        .child("−"),
                                ),
                        ),
                )
                // Interactive minimap canvas
                .child(
                    div()
                        .id("minimap-surface")
                        .w(px(map_w))
                        .h(px(map_h))
                        .rounded(px(4.0))
                        .overflow_hidden()
                        .border_1()
                        .border_color(rgba(0x475569aa))
                        .cursor(CursorStyle::PointingHand)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.is_dragging_minimap = true;
                                this.navigate_minimap_from_mouse(ev.position, true, cx);
                            }),
                        )
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    mm_bounds.set(Some(bounds));
                                },
                                move |bounds, (), window, _| {
                                    window.with_content_mask(
                                        Some(ContentMask { bounds }),
                                        |window| {
                                            window.paint_quad(fill(bounds, bg_canvas));
                                            if let Some(ref img) = tex {
                                                let _ = window.paint_image(
                                                    bounds,
                                                    bounds,
                                                    Corners::default(),
                                                    Arc::clone(img),
                                                    0,
                                                    false,
                                                );
                                            }
                                            let ox = f32::from(bounds.origin.x);
                                            let oy = f32::from(bounds.origin.y);
                                            let bw = f32::from(bounds.size.width).max(1.0);
                                            let bh = f32::from(bounds.size.height).max(1.0);
                                            let sx = bw / cw;
                                            let sy = bh / ch;

                                            // Red diff markers (translucent fill + crisp border so minimap image stays visible)
                                            for (idx, r) in regions.iter().enumerate() {
                                                let rx = ox + r.x as f32 * sx;
                                                let ry = oy + r.y as f32 * sy;
                                                let rw = (r.w as f32 * sx).max(4.0);
                                                let rh = (r.h as f32 * sy).max(4.0);
                                                let is_act = active_region == Some(idx);
                                                let is_chk =
                                                    checked_flags.get(idx).copied().unwrap_or(false);
                                                let (fill_col, border_col) = if is_act {
                                                    (rgba(0xfacc1555), rgb(0xfacc15))
                                                } else if is_chk {
                                                    (rgba(0x10b98133), rgb(0x10b981))
                                                } else {
                                                    (rgba(0xef444444), rgb(0xef4444))
                                                };
                                                window.paint_quad(quad(
                                                    Bounds::new(
                                                        point(px(rx), px(ry)),
                                                        size(px(rw), px(rh)),
                                                    ),
                                                    px(1.5),
                                                    fill_col,
                                                    px(1.5),
                                                    border_col,
                                                    BorderStyle::Solid,
                                                ));
                                            }

                                            // Current visible viewport rectangle
                                            let vx = ox + vis.0 * sx;
                                            let vy = oy + vis.1 * sy;
                                            let vw = ((vis.2 - vis.0) * sx).clamp(6.0, bw);
                                            let vh = ((vis.3 - vis.1) * sy).clamp(6.0, bh);
                                            window.paint_quad(quad(
                                                Bounds::new(
                                                    point(px(vx), px(vy)),
                                                    size(px(vw), px(vh)),
                                                ),
                                                px(1.5),
                                                rgba(0x06b6d424),
                                                px(1.5),
                                                accent,
                                                BorderStyle::Solid,
                                            ));
                                        },
                                    );
                                },
                            )
                            .w_full()
                            .h_full(),
                        ),
                )
                .into_any_element(),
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
        let sample_tip: SharedString = loc.try_sample_tip().into();

        div()
            .flex_1()
            .w_full()
            .bg(t.bg_canvas)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.0))
            .px(px(24.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(5.0))
                    .child(
                        div()
                            .text_size(px(19.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.text_primary)
                            .child(loc.drop_title()),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(t.text_muted)
                            .child(loc.drop_subtitle()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(t.accent)
                            .child(loc.drop_paste_hint()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(16.0))
                    .child(
                        div()
                            .id("drop-card-a")
                            .w(px(290.0))
                            .h(px(164.0))
                            .rounded(px(12.0))
                            .bg(t.bg_card)
                            .border_2()
                            .border_color(t.slot_a)
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(6.0))
                            .px(px(14.0))
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.bg_control_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_slot_dialog(SlotId::A, cx);
                            }))
                            .child(
                                div()
                                    .w(px(36.0))
                                    .h(px(36.0))
                                    .rounded(px(18.0))
                                    .bg(rgba(0x06b6d426))
                                    .border_1()
                                    .border_color(t.slot_a)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(16.0))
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
                                    .text_size(px(11.0))
                                    .text_color(t.text_muted)
                                    .child(loc.slot_a_hint()),
                            )
                            .child(
                                mini_btn("drop-paste-a", loc.paste_btn(), false, t)
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.paste_from_clipboard(Some(SlotId::A), cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("drop-card-b")
                            .w(px(290.0))
                            .h(px(164.0))
                            .rounded(px(12.0))
                            .bg(t.bg_card)
                            .border_2()
                            .border_color(t.slot_b)
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(6.0))
                            .px(px(14.0))
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.bg_control_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_slot_dialog(SlotId::B, cx);
                            }))
                            .child(
                                div()
                                    .w(px(36.0))
                                    .h(px(36.0))
                                    .rounded(px(18.0))
                                    .bg(rgba(0xf43f5e26))
                                    .border_1()
                                    .border_color(t.slot_b)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(16.0))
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
                                    .text_size(px(11.0))
                                    .text_color(t.text_muted)
                                    .child(loc.slot_b_hint()),
                            )
                            .child(
                                mini_btn("drop-paste-b", loc.paste_btn(), false, t)
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.paste_from_clipboard(Some(SlotId::B), cx);
                                    })),
                            ),
                    ),
            )
            // 3-Second Onboarding CTA: One-click Sample Drawings + Folder Batch Compare
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .id("btn-try-sample")
                            .h(px(34.0))
                            .px(px(16.0))
                            .rounded(px(8.0))
                            .bg(t.accent)
                            .border_1()
                            .border_color(t.accent)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.accent_hover))
                            .tooltip(move |_, cx| SimpleTooltip::build(sample_tip.clone(), t, cx))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.load_sample_pair(cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.accent_text)
                                    .child(loc.try_sample_btn()),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-empty-folder-compare")
                            .h(px(34.0))
                            .px(px(14.0))
                            .rounded(px(8.0))
                            .bg(t.bg_control)
                            .border_1()
                            .border_color(t.border_strong)
                            .flex()
                            .items_center()
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |s| s.bg(t.bg_control_hover).border_color(t.accent))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_folder_modal(cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.text_primary)
                                    .child(loc.compare_folders_btn()),
                            ),
                    ),
            )
            // Primary 3 shortcut keycaps (deku-ux-kit)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(keycap("Ctrl+O", t))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(t.text_muted)
                                    .child(loc.shortcut_open_label()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(keycap("Ctrl+K", t))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(t.text_muted)
                                    .child(loc.shortcut_palette_label()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(keycap("Ctrl+V", t))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(t.text_muted)
                                    .child(loc.shortcut_paste_label()),
                            ),
                    ),
            )
    }

    fn render_folder_panel(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let session = self.folder_session.as_ref()?;
        if !self.folder_panel_open {
            return None;
        }
        let t = self.theme();
        let loc = self.loc();
        let counts = session.counts();
        let filtered = session.filtered_indices();
        let dir_a_name = session
            .dir_a
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("A");
        let dir_b_name = session
            .dir_b
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("B");
        let prev_tip: SharedString = loc.folder_prev_tip().into();
        let next_tip: SharedString = loc.folder_next_tip().into();
        let check_tip: SharedString = loc.checklist_checked_tip().into();

        Some(
            div()
                .id("folder-compare-panel")
                .w(px(272.0))
                .h_full()
                .flex_shrink_0()
                .bg(t.bg_toolbar)
                .border_r_1()
                .border_color(t.border)
                .flex()
                .flex_col()
                .overflow_hidden()
                // Header
                .child(
                    div()
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .border_b_1()
                        .border_color(t.border)
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text_primary)
                                        .child(loc.folder_panel_title()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            mini_btn(
                                                "btn-folder-change",
                                                loc.folder_change_btn(),
                                                false,
                                                t,
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.open_folder_modal(cx);
                                            })),
                                        )
                                        .child(
                                            mini_btn("btn-folder-close", "✕", false, t).on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.close_folder_session(cx);
                                                }),
                                            ),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(t.text_muted)
                                .truncate()
                                .child(format!(
                                    "{} ⇄ {}",
                                    truncate_chars(dir_a_name, 14),
                                    truncate_chars(dir_b_name, 14)
                                )),
                        )
                        // Summary counts / scanning status
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(px(10.5))
                                .child(if session.scanning {
                                    div()
                                        .text_color(t.accent)
                                        .child(loc.folder_scanning_progress(
                                            session.scanned_count,
                                            session.total_to_scan,
                                        ))
                                } else {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_color(if counts.different > 0 {
                                                    t.slot_b
                                                } else {
                                                    t.text_muted
                                                })
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .child(format!(
                                                    "{} {}",
                                                    loc.folder_status_diff(),
                                                    counts.different
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_color(t.success)
                                                .child(format!(
                                                    "{} {}",
                                                    loc.folder_status_same(),
                                                    counts.identical
                                                )),
                                        )
                                        .when(counts.only_a + counts.only_b > 0, |el| {
                                            el.child(
                                                div()
                                                    .text_color(t.slot_a)
                                                    .child(format!(
                                                        "+{}",
                                                        counts.only_a + counts.only_b
                                                    )),
                                            )
                                        })
                                })
                                .child(
                                    div()
                                        .text_color(t.text_secondary)
                                        .child(format!("✓ {}/{}", counts.reviewed, counts.total)),
                                ),
                        )
                        // Filter + Prev/Next controls
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(4.0))
                                .child(
                                    mini_btn(
                                        "btn-folder-filter-diff",
                                        loc.folder_filter_diff_only(),
                                        session.filter_diff_only,
                                        t,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_folder_filter_diff_only(cx);
                                    })),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(3.0))
                                        .child(
                                            mini_btn("btn-folder-prev", "◀", false, t)
                                                .tooltip(move |_, cx| {
                                                    SimpleTooltip::build(prev_tip.clone(), t, cx)
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.step_folder_pair(-1, cx);
                                                })),
                                        )
                                        .child(
                                            mini_btn("btn-folder-next", "▶", false, t)
                                                .tooltip(move |_, cx| {
                                                    SimpleTooltip::build(next_tip.clone(), t, cx)
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.step_folder_pair(1, cx);
                                                })),
                                        ),
                                ),
                        ),
                )
                // Scrollable entry list (.id() before .overflow_y_scroll())
                .child(
                    div()
                        .id("folder-diff-list")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scroll()
                        .p(px(6.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .when(filtered.is_empty(), |el| {
                            el.child(
                                div()
                                    .py(px(20.0))
                                    .px(px(10.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(11.5))
                                    .text_color(t.text_muted)
                                    .child(loc.folder_empty_list()),
                            )
                        })
                        .children(filtered.into_iter().map(|idx| {
                            let entry = &session.entries[idx];
                            let is_sel = session.selected_index == Some(idx);
                            let is_rev = entry.reviewed;
                            let tip_clone = check_tip.clone();
                            let (badge_txt, badge_color) = match entry.status {
                                FolderPairStatus::Different => (loc.folder_status_diff(), t.slot_b),
                                FolderPairStatus::Identical => {
                                    (loc.folder_status_same(), t.success)
                                }
                                FolderPairStatus::OnlyInA => {
                                    (loc.folder_status_only_a(), t.slot_a)
                                }
                                FolderPairStatus::OnlyInB => {
                                    (loc.folder_status_only_b(), t.warn)
                                }
                                FolderPairStatus::Error => (loc.folder_status_err(), t.danger),
                                FolderPairStatus::Pending => {
                                    (loc.folder_status_pending(), t.text_muted)
                                }
                            };
                            let detail = match entry.status {
                                FolderPairStatus::Different => {
                                    let pct = entry.diff_percent.unwrap_or(0.0);
                                    format!("Δ {pct:.2}%  ({} reg)", entry.diff_regions)
                                }
                                FolderPairStatus::Identical => "Δ 0.00%".to_string(),
                                FolderPairStatus::Error => entry
                                    .error_msg
                                    .as_deref()
                                    .map(|e| truncate_chars(e, 26))
                                    .unwrap_or_default(),
                                _ => String::new(),
                            };

                            div()
                                .id(("folder-row", idx))
                                .w_full()
                                .px(px(7.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(if is_sel { t.card_selected_bg } else { t.bg_card })
                                .border_1()
                                .border_color(if is_sel {
                                    t.accent
                                } else if is_rev {
                                    t.success
                                } else {
                                    t.border
                                })
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |s| s.border_color(t.accent))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select_folder_entry(idx, cx);
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(5.0))
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(t.bg_control)
                                                        .border_1()
                                                        .border_color(badge_color)
                                                        .text_size(px(9.5))
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(badge_color)
                                                        .child(badge_txt),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_size(px(11.5))
                                                        .font_weight(if is_sel {
                                                            gpui::FontWeight::SEMIBOLD
                                                        } else {
                                                            gpui::FontWeight::MEDIUM
                                                        })
                                                        .text_color(if is_rev {
                                                            t.text_muted
                                                        } else {
                                                            t.text_primary
                                                        })
                                                        .truncate()
                                                        .child(entry.rel_path.clone()),
                                                ),
                                        )
                                        .when(!detail.is_empty(), |el| {
                                            el.child(
                                                div()
                                                    .text_size(px(10.0))
                                                    .text_color(t.text_muted)
                                                    .truncate()
                                                    .child(detail),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .id(("folder-rev", idx))
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .flex_shrink_0()
                                        .rounded(px(5.0))
                                        .bg(if is_rev { t.success } else { t.bg_control })
                                        .border_1()
                                        .border_color(if is_rev {
                                            t.success
                                        } else {
                                            t.border_strong
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor(CursorStyle::PointingHand)
                                        .tooltip(move |_, cx| {
                                            SimpleTooltip::build(tip_clone.clone(), t, cx)
                                        })
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.toggle_folder_entry_reviewed(idx, cx);
                                        }))
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(if is_rev {
                                                    rgb(0xffffff).into()
                                                } else {
                                                    t.text_muted
                                                })
                                                .child("✓"),
                                        ),
                                )
                        })),
                ),
        )
    }

    fn render_folder_modal(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.folder_modal_open {
            return None;
        }
        let t = self.theme();
        let loc = self.loc();
        let path_a_text = self
            .folder_pick_a
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| loc.folder_not_selected().to_string());
        let path_b_text = self
            .folder_pick_b
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| loc.folder_not_selected().to_string());
        let can_start = self.folder_pick_a.is_some() && self.folder_pick_b.is_some();

        Some(
            div()
                .id("folder-modal-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .bg(t.modal_backdrop)
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if !this.is_dialog_open {
                            this.folder_modal_open = false;
                            cx.notify();
                        }
                    }),
                )
                .child(
                    div()
                        .id("folder-modal-card")
                        .w(px(490.0))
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
                                        .child(loc.folder_modal_title()),
                                )
                                .child(mini_btn("btn-fmodal-x", "✕", false, t).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.folder_modal_open = false;
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(t.text_secondary)
                                .child(loc.folder_modal_desc()),
                        )
                        // Folder A picker row
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.slot_a)
                                        .child(loc.folder_a_label()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .h(px(30.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(t.bg_subbar)
                                                .border_1()
                                                .border_color(t.border)
                                                .flex()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .text_color(if self.folder_pick_a.is_some()
                                                        {
                                                            t.text_primary
                                                        } else {
                                                            t.text_muted
                                                        })
                                                        .truncate()
                                                        .child(path_a_text),
                                                ),
                                        )
                                        .child(
                                            modal_btn(
                                                "btn-pick-folder-a",
                                                loc.folder_select_btn(),
                                                false,
                                                t,
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.pick_folder_dialog(SlotId::A, cx);
                                            })),
                                        ),
                                ),
                        )
                        // Folder B picker row
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.slot_b)
                                        .child(loc.folder_b_label()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .h(px(30.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(t.bg_subbar)
                                                .border_1()
                                                .border_color(t.border)
                                                .flex()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .text_color(if self.folder_pick_b.is_some()
                                                        {
                                                            t.text_primary
                                                        } else {
                                                            t.text_muted
                                                        })
                                                        .truncate()
                                                        .child(path_b_text),
                                                ),
                                        )
                                        .child(
                                            modal_btn(
                                                "btn-pick-folder-b",
                                                loc.folder_select_btn(),
                                                false,
                                                t,
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.pick_folder_dialog(SlotId::B, cx);
                                            })),
                                        ),
                                ),
                        )
                        // Footer buttons
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(px(8.0))
                                .child(modal_btn("btn-fmodal-cancel", loc.close(), false, t).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.folder_modal_open = false;
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    modal_btn(
                                        "btn-fmodal-start",
                                        loc.folder_start_btn(),
                                        can_start,
                                        t,
                                    )
                                    .when(!can_start, |el| el.opacity(0.45))
                                    .when(can_start, |el| {
                                        el.on_click(cx.listener(|this, _, _, cx| {
                                            if let (Some(a), Some(b)) =
                                                (this.folder_pick_a.clone(), this.folder_pick_b.clone())
                                            {
                                                this.start_folder_compare(a, b, cx);
                                            }
                                        }))
                                    }),
                                ),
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

    #[cfg(not(feature = "offline"))]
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
                .overlay_mode_badge(self.settings.overlay_palette, self.settings.match_fade)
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

        let loupe_badge: SharedString = match self.settings.loupe_mode {
            LoupeMode::Overlay => loc.loupe_mode_overlay().into(),
            LoupeMode::ImageB => loc.loupe_mode_b().into(),
            LoupeMode::ImageA => loc.loupe_mode_a().into(),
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
            hover_screen_pos: self.canvas.hover_screen_pos,
            loupe_active: self.loupe_active(),
            loupe_mode: self.settings.loupe_mode,
            loupe_badge,
            is_dragging_divider: self.canvas.drag_kind == CompareDragKind::Divider,
            canvas_bg: t.bg_canvas,
            accent: t.accent,
            label_a,
            label_b,
            mode_badge,
            single_slot_hint,
            computing_text,
        };

        let bounds_slot = Rc::clone(&self.canvas.last_bounds);
        let toast_left = self.has_both();
        let palette_overlay = if self.palette.open {
            let items = self.build_palette_items();
            let labels = PaletteLabels {
                empty_message: loc.palette_empty().to_string(),
                hint_navigate: loc.palette_hint_nav().to_string(),
                hint_run: loc.palette_hint_run().to_string(),
                hint_close: loc.palette_hint_close().to_string(),
            };
            render_command_palette(
                &self.palette,
                &items,
                t,
                labels,
                |this: &mut Self, window, cx| this.close_command_palette(window, cx),
                Self::on_palette_select_prev,
                Self::on_palette_select_next,
                |this: &mut Self, idx, cx| {
                    if this.palette.selected_index != idx {
                        this.palette.selected_index = idx;
                        cx.notify();
                    }
                },
                |this: &mut Self, action, window, cx| {
                    this.execute_palette_action(action, window, cx);
                },
                cx,
            )
        } else {
            None
        };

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
            .on_action(cx.listener(|this, _: &ToggleCommandPalette, window, cx| {
                this.toggle_command_palette(window, cx);
            }))
            .on_key_down(cx.listener(Self::on_root_key_down))
            .on_mouse_move(cx.listener(Self::on_root_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_root_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_root_mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::on_root_right_mouse_up))
            .on_mouse_up_out(
                MouseButton::Right,
                cx.listener(Self::on_root_right_mouse_up),
            )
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
            // Optional Row 3: Overlay Fade / Color Palette / Loupe source bar
            .children(self.render_overlay_bar(cx))
            // Optional Row 4: Contextual PDF controls bar
            .children(self.render_pdf_bar(cx))
            // Main workspace (Optional Folder Panel on left, Canvas + Minimap center, Checklist right)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .overflow_hidden()
                    .children(self.render_folder_panel(cx))
                    .when(!self.has_any(), |el| el.child(self.render_empty_workspace(cx)))
                    .when(self.has_any(), |el| {
                        el.child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .flex()
                                .overflow_hidden()
                                .child(render_compare_canvas(
                                    paint_input,
                                    bounds_slot,
                                    Self::on_canvas_mouse_down,
                                    Self::on_canvas_right_down,
                                    Self::on_canvas_wheel,
                                    cx,
                                ))
                                .children(self.render_minimap_overlay(cx)),
                        )
                        .children(self.render_checklist_panel(cx))
                    })
                    .when_some(self.toast.clone(), |el, (msg, is_err)| {
                        let base = div()
                            .absolute()
                            .bottom(px(12.0))
                            .max_w(px(460.0))
                            .px(px(12.0))
                            .py(px(7.0))
                            .rounded(px(7.0))
                            .bg(if is_err { rgb(0x7f1d1d) } else { rgb(0x0f172a) })
                            .border_1()
                            .border_color(if is_err { t.danger } else { t.accent })
                            .text_size(px(11.5))
                            .text_color(rgb(0xf8fafc))
                            .child(msg);
                        el.child(if toast_left {
                            base.left(px(12.0))
                        } else {
                            base.right(px(12.0))
                        })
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
            // Folder batch compare modal (.occlude())
            .children(self.render_folder_modal(cx))
            // Update modal (.occlude())
            .children({
                #[cfg(not(feature = "offline"))]
                {
                    self.render_update_modal(cx)
                }
                #[cfg(feature = "offline")]
                {
                    Option::<gpui::Div>::None
                }
            })
            // Command Palette (.occlude())
            .children(palette_overlay)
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
