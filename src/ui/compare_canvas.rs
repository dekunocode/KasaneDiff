use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    BorderStyle, Bounds, ContentMask, Corners, CursorStyle, Hsla, MouseButton, Pixels, Point,
    RenderImage, ScrollDelta, SharedString, canvas, div, fill, point, prelude::*, px, quad, rgb,
    rgba, size,
};

use crate::diff_engine::{DiffMode, DiffRect};
use crate::settings::LoupeMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareDragKind {
    None,
    Divider,
    Pan,
}

pub struct CompareCanvasState {
    pub split_ratio: f32,
    pub zoom_factor: f32,
    pub is_fit: bool,
    pub pan_x: f32,
    pub pan_y: f32,
    pub drag_kind: CompareDragKind,
    pub last_mouse: Option<Point<Pixels>>,
    pub hover_img_pos: Option<(f32, f32)>,
    pub hover_screen_pos: Option<Point<Pixels>>,
    pub last_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Default for CompareCanvasState {
    fn default() -> Self {
        Self {
            split_ratio: 0.5,
            zoom_factor: 1.0,
            is_fit: true,
            pan_x: 0.0,
            pan_y: 0.0,
            drag_kind: CompareDragKind::None,
            last_mouse: None,
            hover_img_pos: None,
            hover_screen_pos: None,
            last_bounds: Rc::new(Cell::new(None)),
        }
    }
}

impl CompareCanvasState {
    pub fn reset_fit(&mut self) {
        self.is_fit = true;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
    }

    pub fn set_zoom(&mut self, factor: f32) {
        self.is_fit = false;
        self.zoom_factor = factor.clamp(0.05, 16.0);
    }

    pub fn step_zoom(&mut self, ratio: f32, canvas_size: (u32, u32), mode: DiffMode) {
        let cur = self.current_effective_scale(canvas_size, mode);
        self.is_fit = false;
        self.zoom_factor = (cur * ratio).clamp(0.05, 16.0);
    }

    pub fn current_effective_scale(&self, canvas_size: (u32, u32), mode: DiffMode) -> f32 {
        let Some(bounds) = self.last_bounds.get() else {
            return if self.is_fit { 1.0 } else { self.zoom_factor };
        };
        let vp_w = if mode == DiffMode::SideBySide {
            f32::from(bounds.size.width) * 0.5
        } else {
            f32::from(bounds.size.width)
        };
        let vp_h = f32::from(bounds.size.height);
        self.effective_scale(canvas_size.0, canvas_size.1, vp_w, vp_h)
    }

    pub fn effective_scale(&self, img_w: u32, img_h: u32, viewport_w: f32, viewport_h: f32) -> f32 {
        if !self.is_fit {
            return self.zoom_factor;
        }
        let avail_w = (viewport_w - 28.0).max(32.0);
        let avail_h = (viewport_h - 48.0).max(32.0);
        let sx = avail_w / (img_w.max(1) as f32);
        let sy = avail_h / (img_h.max(1) as f32);
        sx.min(sy).clamp(0.05, 8.0)
    }

    pub fn is_near_divider(&self, mouse_x: Pixels) -> bool {
        let Some(bounds) = self.last_bounds.get() else {
            return false;
        };
        let split_x = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * self.split_ratio;
        (f32::from(mouse_x) - split_x).abs() <= 16.0
    }

    pub fn update_split_from_x(&mut self, mouse_x: Pixels) {
        if let Some(bounds) = self.last_bounds.get() {
            let w = f32::from(bounds.size.width).max(1.0);
            self.split_ratio =
                ((f32::from(mouse_x) - f32::from(bounds.origin.x)) / w).clamp(0.02, 0.98);
        }
    }

    /// Updates the cursor's image-space and screen-space coordinates for Side-by-Side
    /// synchronized guide rendering and the 3.5x Loupe magnifier.
    pub fn update_hover_pos(
        &mut self,
        mouse_pos: Point<Pixels>,
        canvas_size: (u32, u32),
        mode: DiffMode,
    ) {
        let Some(bounds) = self.last_bounds.get() else {
            self.hover_img_pos = None;
            self.hover_screen_pos = None;
            return;
        };
        let mx = f32::from(mouse_pos.x);
        let my = f32::from(mouse_pos.y);
        let bx = f32::from(bounds.origin.x);
        let by = f32::from(bounds.origin.y);
        let bw = f32::from(bounds.size.width);
        let bh = f32::from(bounds.size.height);

        if mx < bx || mx > bx + bw || my < by || my > by + bh {
            self.hover_img_pos = None;
            self.hover_screen_pos = None;
            return;
        }

        let pane = if mode == DiffMode::SideBySide {
            let half = bw * 0.5;
            if mx <= bx + half {
                Bounds::new(bounds.origin, size(px(half), bounds.size.height))
            } else {
                Bounds::new(
                    point(px(bx + half), bounds.origin.y),
                    size(px(bw - half), bounds.size.height),
                )
            }
        } else {
            bounds
        };

        let scale = self.effective_scale(
            canvas_size.0,
            canvas_size.1,
            f32::from(pane.size.width),
            bh,
        );
        let dest = compute_dest_bounds(
            pane,
            canvas_size.0,
            canvas_size.1,
            scale,
            self.pan_x,
            self.pan_y,
            self.is_fit,
        );
        let ix = (mx - f32::from(dest.origin.x)) / scale.max(1e-5);
        let iy = (my - f32::from(dest.origin.y)) / scale.max(1e-5);
        if ix >= 0.0 && iy >= 0.0 && ix <= canvas_size.0 as f32 && iy <= canvas_size.1 as f32 {
            self.hover_img_pos = Some((ix, iy));
            self.hover_screen_pos = Some(mouse_pos);
        } else {
            self.hover_img_pos = None;
            self.hover_screen_pos = None;
        }
    }

    /// Returns the currently visible image-space rectangle `(x0, y0, x1, y1)` clamped to
    /// `[0..canvas_w, 0..canvas_h]`, used to render the viewport frame on the minimap.
    pub fn visible_image_rect(
        &self,
        canvas_size: (u32, u32),
        mode: DiffMode,
    ) -> (f32, f32, f32, f32) {
        let cw = canvas_size.0.max(1) as f32;
        let ch = canvas_size.1.max(1) as f32;
        let Some(bounds) = self.last_bounds.get() else {
            return (0.0, 0.0, cw, ch);
        };
        let vp_w = if mode == DiffMode::SideBySide {
            (f32::from(bounds.size.width) * 0.5).max(1.0)
        } else {
            f32::from(bounds.size.width).max(1.0)
        };
        let vp_h = f32::from(bounds.size.height).max(1.0);
        let pane = Bounds::new(point(px(0.0), px(0.0)), size(px(vp_w), px(vp_h)));
        let scale = self.effective_scale(canvas_size.0, canvas_size.1, vp_w, vp_h);
        let dest = compute_dest_bounds(
            pane,
            canvas_size.0,
            canvas_size.1,
            scale,
            self.pan_x,
            self.pan_y,
            self.is_fit,
        );
        let ox = f32::from(dest.origin.x);
        let oy = f32::from(dest.origin.y);
        let x0 = ((0.0 - ox) / scale.max(1e-5)).clamp(0.0, cw);
        let y0 = ((0.0 - oy) / scale.max(1e-5)).clamp(0.0, ch);
        let x1 = ((vp_w - ox) / scale.max(1e-5)).clamp(0.0, cw);
        let y1 = ((vp_h - oy) / scale.max(1e-5)).clamp(0.0, ch);
        (x0, y0, x1.max(x0), y1.max(y0))
    }

    /// Pans (and optionally zooms in if currently in Fit view) to center image point `(ix, iy)`.
    pub fn center_on_image_point(
        &mut self,
        ix: f32,
        iy: f32,
        canvas_size: (u32, u32),
        mode: DiffMode,
        zoom_in_if_fit: bool,
    ) {
        if self.is_fit {
            let fit_scale = self.current_effective_scale(canvas_size, mode);
            self.is_fit = false;
            self.zoom_factor = if zoom_in_if_fit {
                (fit_scale * 2.0).clamp(0.5, 4.0)
            } else {
                fit_scale
            };
        }
        let scale = self.zoom_factor;
        let img_cx = canvas_size.0 as f32 * 0.5;
        let img_cy = canvas_size.1 as f32 * 0.5;
        self.pan_x = (img_cx - ix) * scale;
        self.pan_y = (img_cy - iy) * scale;
    }

    pub fn handle_wheel(
        &mut self,
        delta: ScrollDelta,
        mouse_pos: Point<Pixels>,
        canvas_size: (u32, u32),
        mode: DiffMode,
    ) {
        let Some(bounds) = self.last_bounds.get() else {
            return;
        };
        let dy = match delta {
            ScrollDelta::Lines(pt) => pt.y,
            ScrollDelta::Pixels(pt) => f32::from(pt.y) / 24.0,
        };
        if dy.abs() < 0.001 {
            return;
        }

        let (vp_origin_x, vp_w) = if mode == DiffMode::SideBySide {
            let half = f32::from(bounds.size.width) * 0.5;
            if f32::from(mouse_pos.x) <= f32::from(bounds.origin.x) + half {
                (f32::from(bounds.origin.x), half)
            } else {
                (f32::from(bounds.origin.x) + half, half)
            }
        } else {
            (f32::from(bounds.origin.x), f32::from(bounds.size.width))
        };
        let vp_origin_y = f32::from(bounds.origin.y);
        let vp_h = f32::from(bounds.size.height);

        let old_scale = self.effective_scale(canvas_size.0, canvas_size.1, vp_w, vp_h);
        let step = if dy > 0.0 { 1.16 } else { 1.0 / 1.16 };
        let new_scale = (old_scale * step).clamp(0.05, 16.0);

        let center_x = vp_origin_x + vp_w * 0.5;
        let top_reserve = if self.is_fit { 26.0 } else { 0.0 };
        let usable_h = (vp_h - top_reserve).max(1.0);
        let center_y = vp_origin_y + top_reserve + usable_h * 0.5;

        let from_cx = f32::from(mouse_pos.x) - center_x - self.pan_x;
        let from_cy = f32::from(mouse_pos.y) - center_y - self.pan_y;
        let ratio = new_scale / old_scale.max(0.001);

        // When transitioning from is_fit=true to is_fit=false, top_reserve drops from 26 -> 0
        let new_center_y = vp_origin_y + vp_h * 0.5;
        self.pan_x = f32::from(mouse_pos.x) - center_x - from_cx * ratio;
        self.pan_y = f32::from(mouse_pos.y) - new_center_y - from_cy * ratio;
        self.is_fit = false;
        self.zoom_factor = new_scale;
    }

    /// Zooms and pans so `rect` is comfortably framed at the center of the viewport.
    pub fn jump_to_rect(&mut self, rect: DiffRect, canvas_size: (u32, u32), mode: DiffMode) {
        let (vp_w, vp_h) = self
            .last_bounds
            .get()
            .map(|b| {
                let w = if mode == DiffMode::SideBySide {
                    f32::from(b.size.width) * 0.5
                } else {
                    f32::from(b.size.width)
                };
                (w.max(120.0), f32::from(b.size.height).max(120.0))
            })
            .unwrap_or((1000.0, 620.0));

        let fit_scale = {
            let avail_w = (vp_w - 28.0).max(32.0);
            let avail_h = (vp_h - 48.0).max(32.0);
            (avail_w / canvas_size.0.max(1) as f32)
                .min(avail_h / canvas_size.1.max(1) as f32)
                .clamp(0.05, 8.0)
        };

        // Aim for the diff box to occupy ~40% of the viewport, zoomed in at least 1.6x fit_scale
        let target_w = (rect.w as f32).max(48.0);
        let target_h = (rect.h as f32).max(48.0);
        let ideal = ((vp_w * 0.42) / target_w).min((vp_h * 0.42) / target_h);
        let new_scale = ideal.clamp((fit_scale * 1.5).min(4.0), 6.0);

        let (rcx, rcy) = rect.center();
        let img_cx = canvas_size.0 as f32 * 0.5;
        let img_cy = canvas_size.1 as f32 * 0.5;

        self.is_fit = false;
        self.zoom_factor = new_scale;
        self.pan_x = (img_cx - rcx) * new_scale;
        self.pan_y = (img_cy - rcy) * new_scale;
    }
}

pub struct ComparePaintInput {
    pub img_a: Option<Arc<RenderImage>>,
    pub img_b: Option<Arc<RenderImage>>,
    pub red_blue: Option<Arc<RenderImage>>,
    pub heatmap: Option<Arc<RenderImage>>,
    pub size_a: (u32, u32),
    pub size_b: (u32, u32),
    pub canvas_size: (u32, u32),
    pub offset_b: (i32, i32),
    pub mode: DiffMode,
    pub split_ratio: f32,
    pub blink_show_b: bool,
    pub zoom_factor: f32,
    pub is_fit: bool,
    pub pan_x: f32,
    pub pan_y: f32,
    pub regions: Vec<DiffRect>,
    pub show_boxes: bool,
    pub active_region: Option<usize>,
    pub hover_img_pos: Option<(f32, f32)>,
    pub hover_screen_pos: Option<Point<Pixels>>,
    pub loupe_active: bool,
    pub loupe_mode: LoupeMode,
    pub loupe_badge: SharedString,
    pub is_dragging_divider: bool,
    pub canvas_bg: Hsla,
    pub accent: Hsla,
    pub label_a: SharedString,
    pub label_b: SharedString,
    pub mode_badge: SharedString,
    pub single_slot_hint: Option<SharedString>,
    pub computing_text: Option<SharedString>,
}

const LOUPE_SIZE: f32 = 196.0;
const LOUPE_MAGNIFICATION: f32 = 3.5;

fn compute_loupe_rect(bounds: Bounds<Pixels>, cursor: Point<Pixels>) -> Bounds<Pixels> {
    let bx = f32::from(bounds.origin.x);
    let by = f32::from(bounds.origin.y);
    let bw = f32::from(bounds.size.width);
    let bh = f32::from(bounds.size.height);
    let sx = f32::from(cursor.x);
    let sy = f32::from(cursor.y);

    let mut lx = sx + 22.0;
    let mut ly = sy - LOUPE_SIZE - 18.0;
    if lx + LOUPE_SIZE > bx + bw - 8.0 {
        lx = sx - LOUPE_SIZE - 22.0;
    }
    if ly < by + 8.0 {
        ly = sy + 22.0;
    }
    let max_lx = (bx + bw - LOUPE_SIZE - 8.0).max(bx + 8.0);
    let max_ly = (by + bh - LOUPE_SIZE - 8.0).max(by + 8.0);
    lx = lx.clamp(bx + 8.0, max_lx);
    ly = ly.clamp(by + 8.0, max_ly);

    Bounds::new(point(px(lx), px(ly)), size(px(LOUPE_SIZE), px(LOUPE_SIZE)))
}

#[allow(clippy::too_many_arguments)]
fn paint_loupe(
    window: &mut gpui::Window,
    bounds: Bounds<Pixels>,
    input: &ComparePaintInput,
    base_scale: f32,
    hover_img: (f32, f32),
    cursor_screen: Point<Pixels>,
) {
    let lens = compute_loupe_rect(bounds, cursor_screen);
    let sx = f32::from(cursor_screen.x);
    let sy = f32::from(cursor_screen.y);

    // Small target ring around exact cursor point
    window.paint_quad(quad(
        Bounds::new(point(px(sx - 6.0), px(sy - 6.0)), size(px(12.0), px(12.0))),
        px(6.0),
        rgba(0x00000000),
        px(1.5),
        input.accent,
        BorderStyle::Solid,
    ));

    // Soft shadow behind lens
    let shadow = Bounds::new(
        point(
            px(f32::from(lens.origin.x) - 3.0),
            px(f32::from(lens.origin.y) - 2.0),
        ),
        size(px(LOUPE_SIZE + 6.0), px(LOUPE_SIZE + 6.0)),
    );
    window.paint_quad(quad(
        shadow,
        px(11.0),
        rgba(0x02061799),
        px(0.0),
        rgba(0x00000000),
        BorderStyle::Solid,
    ));

    let loupe_scale = (base_scale * LOUPE_MAGNIFICATION).clamp(1.25, 24.0);
    let (tex_opt, img_size, img_off) = match input.loupe_mode {
        LoupeMode::Overlay => {
            let tex = if input.mode == DiffMode::Heatmap {
                input.heatmap.as_ref().or(input.red_blue.as_ref())
            } else {
                input.red_blue.as_ref().or(input.img_a.as_ref())
            };
            (tex, input.canvas_size, (0, 0))
        }
        LoupeMode::ImageB => (input.img_b.as_ref(), input.size_b, input.offset_b),
        LoupeMode::ImageA => (input.img_a.as_ref(), input.size_a, (0, 0)),
    };

    window.with_content_mask(Some(ContentMask { bounds: lens }), |window| {
        window.paint_quad(fill(lens, input.canvas_bg));

        if let Some(tex) = tex_opt {
            let lens_cx = f32::from(lens.origin.x) + LOUPE_SIZE * 0.5;
            let lens_cy = f32::from(lens.origin.y) + LOUPE_SIZE * 0.5;
            let dest_x = lens_cx - (hover_img.0 - img_off.0 as f32) * loupe_scale;
            let dest_y = lens_cy - (hover_img.1 - img_off.1 as f32) * loupe_scale;
            let dest = Bounds::new(
                point(px(dest_x), px(dest_y)),
                size(
                    px(img_size.0 as f32 * loupe_scale),
                    px(img_size.1 as f32 * loupe_scale),
                ),
            );
            let _ = window.paint_image(lens, dest, Corners::default(), Arc::clone(tex), 0, false);
        }

        // Precision center reticle (open center so target pixel is unobscured)
        let cx = f32::from(lens.origin.x) + LOUPE_SIZE * 0.5;
        let cy = f32::from(lens.origin.y) + LOUPE_SIZE * 0.5;
        let tick_col = rgba(0xfacc15cc);
        // Horizontal ticks
        window.paint_quad(fill(
            Bounds::new(point(px(cx - 18.0), px(cy - 0.5)), size(px(12.0), px(1.0))),
            tick_col,
        ));
        window.paint_quad(fill(
            Bounds::new(point(px(cx + 6.0), px(cy - 0.5)), size(px(12.0), px(1.0))),
            tick_col,
        ));
        // Vertical ticks
        window.paint_quad(fill(
            Bounds::new(point(px(cx - 0.5), px(cy - 18.0)), size(px(1.0), px(12.0))),
            tick_col,
        ));
        window.paint_quad(fill(
            Bounds::new(point(px(cx - 0.5), px(cy + 6.0)), size(px(1.0), px(12.0))),
            tick_col,
        ));
    });

    // Crisp lens frame border
    window.paint_quad(quad(
        lens,
        px(8.0),
        rgba(0x00000000),
        px(2.0),
        input.accent,
        BorderStyle::Solid,
    ));
}

fn compute_dest_bounds(
    viewport: Bounds<Pixels>,
    canvas_w: u32,
    canvas_h: u32,
    scale: f32,
    pan_x: f32,
    pan_y: f32,
    is_fit: bool,
) -> Bounds<Pixels> {
    let w = (canvas_w as f32) * scale;
    let h = (canvas_h as f32) * scale;
    let cx = f32::from(viewport.origin.x) + f32::from(viewport.size.width) * 0.5 + pan_x;
    let top_reserve = if is_fit { 26.0 } else { 0.0 };
    let usable_h = (f32::from(viewport.size.height) - top_reserve).max(1.0);
    let cy = f32::from(viewport.origin.y) + top_reserve + usable_h * 0.5 + pan_y;
    Bounds::new(point(px(cx - w * 0.5), px(cy - h * 0.5)), size(px(w), px(h)))
}

fn sub_image_bounds(
    canvas_dest: Bounds<Pixels>,
    img_size: (u32, u32),
    offset: (i32, i32),
    scale: f32,
) -> Bounds<Pixels> {
    let ox = f32::from(canvas_dest.origin.x) + (offset.0 as f32) * scale;
    let oy = f32::from(canvas_dest.origin.y) + (offset.1 as f32) * scale;
    Bounds::new(
        point(px(ox), px(oy)),
        size(px(img_size.0 as f32 * scale), px(img_size.1 as f32 * scale)),
    )
}

fn paint_diff_boxes(
    window: &mut gpui::Window,
    clip: Bounds<Pixels>,
    canvas_dest: Bounds<Pixels>,
    scale: f32,
    regions: &[DiffRect],
    active: Option<usize>,
) {
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        let ox = f32::from(canvas_dest.origin.x);
        let oy = f32::from(canvas_dest.origin.y);
        for (idx, r) in regions.iter().enumerate() {
            let is_active = active == Some(idx);
            let rx = ox + r.x as f32 * scale;
            let ry = oy + r.y as f32 * scale;
            let rw = (r.w as f32 * scale).max(6.0);
            let rh = (r.h as f32 * scale).max(6.0);
            let rect = Bounds::new(point(px(rx), px(ry)), size(px(rw), px(rh)));

            if is_active {
                // Outer halo + bright yellow-amber active highlight
                let halo = Bounds::new(
                    point(px(rx - 3.0), px(ry - 3.0)),
                    size(px(rw + 6.0), px(rh + 6.0)),
                );
                window.paint_quad(quad(
                    halo,
                    px(4.0),
                    rgba(0xfacc1524),
                    px(2.5),
                    rgb(0xfacc15),
                    BorderStyle::Solid,
                ));
            }
            let border_col = if is_active {
                rgb(0x06b6d4)
            } else {
                rgb(0xf59e0b)
            };
            let fill_col = if is_active {
                rgba(0x06b6d416)
            } else {
                rgba(0xf59e0b12)
            };
            window.paint_quad(quad(
                rect,
                px(2.0),
                fill_col,
                px(if is_active { 2.0 } else { 1.5 }),
                border_col,
                BorderStyle::Solid,
            ));
        }
    });
}

fn paint_sync_crosshair(
    window: &mut gpui::Window,
    clip: Bounds<Pixels>,
    canvas_dest: Bounds<Pixels>,
    scale: f32,
    hover_img_pos: (f32, f32),
) {
    let cx = f32::from(canvas_dest.origin.x) + hover_img_pos.0 * scale;
    let cy = f32::from(canvas_dest.origin.y) + hover_img_pos.1 * scale;
    let clip_x = f32::from(clip.origin.x);
    let clip_y = f32::from(clip.origin.y);
    let clip_w = f32::from(clip.size.width);
    let clip_h = f32::from(clip.size.height);
    if cx < clip_x || cx > clip_x + clip_w || cy < clip_y || cy > clip_y + clip_h {
        return;
    }

    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        // Horizontal and vertical translucent guide lines
        window.paint_quad(fill(
            Bounds::new(point(clip.origin.x, px(cy - 0.5)), size(clip.size.width, px(1.0))),
            rgba(0x06b6d4aa),
        ));
        window.paint_quad(fill(
            Bounds::new(point(px(cx - 0.5), clip.origin.y), size(px(1.0), clip.size.height)),
            rgba(0x06b6d4aa),
        ));
        // Precision ring at exact synced point
        window.paint_quad(quad(
            Bounds::new(point(px(cx - 7.0), px(cy - 7.0)), size(px(14.0), px(14.0))),
            px(7.0),
            rgba(0x00000000),
            px(1.5),
            rgb(0xfacc15),
            BorderStyle::Solid,
        ));
    });
}

pub fn render_compare_canvas<V: 'static>(
    input: ComparePaintInput,
    bounds_slot: Rc<Cell<Option<Bounds<Pixels>>>>,
    on_down: impl Fn(&mut V, &gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::Context<V>) + 'static,
    on_right_down: impl Fn(&mut V, &gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::Context<V>)
        + 'static,
    on_wheel: impl Fn(&mut V, &gpui::ScrollEvent, &mut gpui::Window, &mut gpui::Context<V>) + 'static,
    cx: &mut gpui::Context<V>,
) -> impl IntoElement {
    let mode = input.mode;
    let blink_show_b = input.blink_show_b;
    let label_a = input.label_a.clone();
    let label_b = input.label_b.clone();
    let mode_badge = input.mode_badge.clone();
    let single_slot_hint = input.single_slot_hint.clone();
    let computing_text = input.computing_text.clone();
    let is_dragging_divider = input.is_dragging_divider;
    let accent = input.accent;
    let has_both = input.img_a.is_some() && input.img_b.is_some();
    let loupe_pill: Option<(f32, f32, SharedString)> = if input.loupe_active && has_both {
        match (bounds_slot.get(), input.hover_screen_pos, input.hover_img_pos) {
            (Some(b), Some(cursor), Some((ix, iy))) => {
                let lens = compute_loupe_rect(b, cursor);
                let rel_x = f32::from(lens.origin.x) - f32::from(b.origin.x);
                let rel_y = f32::from(lens.origin.y) - f32::from(b.origin.y);
                let text = format!(
                    "3.5× {} ({:.0}, {:.0})",
                    input.loupe_badge,
                    ix.round(),
                    iy.round()
                );
                Some((rel_x + 4.0, rel_y + LOUPE_SIZE - 22.0, text.into()))
            }
            _ => None,
        }
    } else {
        None
    };

    let bounds_prepaint = Rc::clone(&bounds_slot);

    div()
        .id("kasanediff-canvas-host")
        .relative()
        .flex_1()
        .w_full()
        .h_full()
        .overflow_hidden()
        .cursor(if is_dragging_divider {
            CursorStyle::ResizeLeftRight
        } else if input.loupe_active {
            CursorStyle::Crosshair
        } else {
            CursorStyle::OpenHand
        })
        .on_mouse_down(MouseButton::Left, cx.listener(on_down))
        .on_mouse_down(MouseButton::Right, cx.listener(on_right_down))
        .on_scroll(cx.listener(on_wheel))
        .child(
            canvas(
                move |bounds, _window, _cx| {
                    bounds_prepaint.set(Some(bounds));
                },
                move |bounds, (), window, _cx| {
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        window.paint_quad(fill(bounds, input.canvas_bg));

                        let (cw, ch) = input.canvas_size;
                        if cw == 0 || ch == 0 {
                            return;
                        }
                        let scale_for = |vp_w: f32, vp_h: f32| -> f32 {
                            if !input.is_fit {
                                return input.zoom_factor;
                            }
                            let avail_w = (vp_w - 28.0).max(32.0);
                            let avail_h = (vp_h - 48.0).max(32.0);
                            (avail_w / cw as f32).min(avail_h / ch as f32).clamp(0.05, 8.0)
                        };

                        // Single-file preview if only A or B is loaded
                        if input.img_a.is_none() || input.img_b.is_none() {
                            if let Some(only) = input.img_a.as_ref().or(input.img_b.as_ref()) {
                                let scale = scale_for(
                                    f32::from(bounds.size.width),
                                    f32::from(bounds.size.height),
                                );
                                let dest = compute_dest_bounds(
                                    bounds,
                                    cw,
                                    ch,
                                    scale,
                                    input.pan_x,
                                    input.pan_y,
                                    input.is_fit,
                                );
                                let _ = window.paint_image(
                                    bounds,
                                    dest,
                                    Corners::default(),
                                    Arc::clone(only),
                                    0,
                                    false,
                                );
                            }
                            return;
                        }

                        let img_a = input.img_a.as_ref().unwrap();
                        let img_b = input.img_b.as_ref().unwrap();

                        match input.mode {
                            DiffMode::RedBlue | DiffMode::Heatmap => {
                                let target = if input.mode == DiffMode::RedBlue {
                                    input.red_blue.as_ref().unwrap_or(img_a)
                                } else {
                                    input.heatmap.as_ref().unwrap_or(img_b)
                                };
                                let scale = scale_for(
                                    f32::from(bounds.size.width),
                                    f32::from(bounds.size.height),
                                );
                                let dest = compute_dest_bounds(
                                    bounds,
                                    cw,
                                    ch,
                                    scale,
                                    input.pan_x,
                                    input.pan_y,
                                    input.is_fit,
                                );
                                let _ = window.paint_image(
                                    bounds,
                                    dest,
                                    Corners::default(),
                                    Arc::clone(target),
                                    0,
                                    false,
                                );
                                if input.show_boxes && !input.regions.is_empty() {
                                    paint_diff_boxes(
                                        window,
                                        bounds,
                                        dest,
                                        scale,
                                        &input.regions,
                                        input.active_region,
                                    );
                                }
                            }
                            DiffMode::Swipe => {
                                let bw = f32::from(bounds.size.width);
                                let bh = f32::from(bounds.size.height);
                                let scale = scale_for(bw, bh);
                                let dest = compute_dest_bounds(
                                    bounds,
                                    cw,
                                    ch,
                                    scale,
                                    input.pan_x,
                                    input.pan_y,
                                    input.is_fit,
                                );
                                let dest_a = sub_image_bounds(dest, input.size_a, (0, 0), scale);
                                let dest_b =
                                    sub_image_bounds(dest, input.size_b, input.offset_b, scale);

                                let split_w =
                                    (bw * input.split_ratio).clamp(1.0, (bw - 1.0).max(1.0));
                                let split_x = f32::from(bounds.origin.x) + split_w;
                                let left_clip = Bounds::new(
                                    bounds.origin,
                                    size(px(split_w), bounds.size.height),
                                );
                                let right_clip = Bounds::new(
                                    point(px(split_x), bounds.origin.y),
                                    size(px((bw - split_w).max(0.0)), bounds.size.height),
                                );

                                let _ = window.paint_image(
                                    left_clip,
                                    dest_a,
                                    Corners::default(),
                                    Arc::clone(img_a),
                                    0,
                                    false,
                                );
                                let _ = window.paint_image(
                                    right_clip,
                                    dest_b,
                                    Corners::default(),
                                    Arc::clone(img_b),
                                    0,
                                    false,
                                );

                                if input.show_boxes && !input.regions.is_empty() {
                                    paint_diff_boxes(
                                        window,
                                        bounds,
                                        dest,
                                        scale,
                                        &input.regions,
                                        input.active_region,
                                    );
                                }

                                // Crisp divider shadow + line + handle pill
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(px(split_x - 2.0), bounds.origin.y),
                                        size(px(4.0), bounds.size.height),
                                    ),
                                    rgba(0x00000088),
                                ));
                                let line_col: Hsla = if is_dragging_divider {
                                    accent
                                } else {
                                    rgb(0xffffff).into()
                                };
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(px(split_x - 0.75), bounds.origin.y),
                                        size(px(1.5), bounds.size.height),
                                    ),
                                    line_col,
                                ));

                                let mid_y = f32::from(bounds.origin.y) + bh * 0.5;
                                let pill_bg: Hsla = if is_dragging_divider {
                                    accent
                                } else {
                                    rgba(0x0f172add).into()
                                };
                                window.paint_quad(quad(
                                    Bounds::new(
                                        point(px(split_x - 16.0), px(mid_y - 12.0)),
                                        size(px(32.0), px(24.0)),
                                    ),
                                    px(12.0),
                                    pill_bg,
                                    px(1.5),
                                    rgb(0xffffff),
                                    BorderStyle::Solid,
                                ));
                                for dx in [-4.0f32, 2.5f32] {
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(px(split_x + dx), px(mid_y - 5.0)),
                                            size(px(1.5), px(10.0)),
                                        ),
                                        rgb(0xffffff),
                                    ));
                                }
                            }
                            DiffMode::SideBySide => {
                                let bw = f32::from(bounds.size.width);
                                let bh = f32::from(bounds.size.height);
                                let half_w = bw * 0.5;
                                let left_half = Bounds::new(
                                    bounds.origin,
                                    size(px(half_w), bounds.size.height),
                                );
                                let right_half = Bounds::new(
                                    point(px(f32::from(bounds.origin.x) + half_w), bounds.origin.y),
                                    size(px(bw - half_w), bounds.size.height),
                                );
                                let scale = scale_for(half_w, bh);
                                let dest_l = compute_dest_bounds(
                                    left_half,
                                    cw,
                                    ch,
                                    scale,
                                    input.pan_x,
                                    input.pan_y,
                                    input.is_fit,
                                );
                                let dest_r = compute_dest_bounds(
                                    right_half,
                                    cw,
                                    ch,
                                    scale,
                                    input.pan_x,
                                    input.pan_y,
                                    input.is_fit,
                                );
                                let img_dest_l =
                                    sub_image_bounds(dest_l, input.size_a, (0, 0), scale);
                                let img_dest_r =
                                    sub_image_bounds(dest_r, input.size_b, input.offset_b, scale);

                                let _ = window.paint_image(
                                    left_half,
                                    img_dest_l,
                                    Corners::default(),
                                    Arc::clone(img_a),
                                    0,
                                    false,
                                );
                                let _ = window.paint_image(
                                    right_half,
                                    img_dest_r,
                                    Corners::default(),
                                    Arc::clone(img_b),
                                    0,
                                    false,
                                );

                                if input.show_boxes && !input.regions.is_empty() {
                                    paint_diff_boxes(
                                        window,
                                        left_half,
                                        dest_l,
                                        scale,
                                        &input.regions,
                                        input.active_region,
                                    );
                                    paint_diff_boxes(
                                        window,
                                        right_half,
                                        dest_r,
                                        scale,
                                        &input.regions,
                                        input.active_region,
                                    );
                                }

                                if let Some(hpos) = input.hover_img_pos {
                                    paint_sync_crosshair(window, left_half, dest_l, scale, hpos);
                                    paint_sync_crosshair(window, right_half, dest_r, scale, hpos);
                                }

                                // Center separator
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(
                                            px(f32::from(bounds.origin.x) + half_w - 0.75),
                                            bounds.origin.y,
                                        ),
                                        size(px(1.5), bounds.size.height),
                                    ),
                                    rgba(0x94a3b8aa),
                                ));
                            }
                            DiffMode::Blink => {
                                let scale = scale_for(
                                    f32::from(bounds.size.width),
                                    f32::from(bounds.size.height),
                                );
                                let dest = compute_dest_bounds(
                                    bounds,
                                    cw,
                                    ch,
                                    scale,
                                    input.pan_x,
                                    input.pan_y,
                                    input.is_fit,
                                );
                                let (active_img, img_dest) = if input.blink_show_b {
                                    (
                                        img_b,
                                        sub_image_bounds(
                                            dest,
                                            input.size_b,
                                            input.offset_b,
                                            scale,
                                        ),
                                    )
                                } else {
                                    (img_a, sub_image_bounds(dest, input.size_a, (0, 0), scale))
                                };
                                let _ = window.paint_image(
                                    bounds,
                                    img_dest,
                                    Corners::default(),
                                    Arc::clone(active_img),
                                    0,
                                    false,
                                );
                                if input.show_boxes && !input.regions.is_empty() {
                                    paint_diff_boxes(
                                        window,
                                        bounds,
                                        dest,
                                        scale,
                                        &input.regions,
                                        input.active_region,
                                    );
                                }
                            }
                        }

                        // Cursor-tracking 3.5x Loupe magnifier overlay
                        if input.loupe_active
                            && let (Some(hover_img), Some(cursor_screen)) =
                                (input.hover_img_pos, input.hover_screen_pos)
                        {
                            let pane_w = if input.mode == DiffMode::SideBySide {
                                f32::from(bounds.size.width) * 0.5
                            } else {
                                f32::from(bounds.size.width)
                            };
                            let base_scale = scale_for(pane_w, f32::from(bounds.size.height));
                            paint_loupe(
                                window,
                                bounds,
                                &input,
                                base_scale,
                                hover_img,
                                cursor_screen,
                            );
                        }
                    });
                },
            )
            .w_full()
            .h_full(),
        )
        .when_some(loupe_pill, |el, (lx, ly, caption)| {
            el.child(
                div()
                    .absolute()
                    .left(px(lx))
                    .top(px(ly))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(rgba(0x020617dd))
                    .text_size(px(10.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(0xf8fafc))
                    .child(caption),
            )
        })
        // Corner indicator badges
        .when(has_both && (mode == DiffMode::Swipe || mode == DiffMode::SideBySide), |el| {
            el.child(
                floating_pill(label_a.clone(), rgb(0x22d3ee).into())
                    .top(px(8.0))
                    .left(px(8.0)),
            )
            .child(
                floating_pill(label_b.clone(), rgb(0xfb7185).into())
                    .top(px(8.0))
                    .right(px(8.0)),
            )
        })
        .when(has_both && (mode == DiffMode::RedBlue || mode == DiffMode::Heatmap), |el| {
            el.child(
                floating_pill(mode_badge.clone(), rgb(0xf8fafc).into())
                    .top(px(8.0))
                    .left(px(8.0)),
            )
        })
        .when(has_both && mode == DiffMode::Blink, |el| {
            let (lbl, dot_col) = if blink_show_b {
                (label_b.clone(), rgb(0xfb7185).into())
            } else {
                (label_a.clone(), rgb(0x22d3ee).into())
            };
            el.child(floating_pill(lbl, dot_col).top(px(8.0)).left(px(8.0)))
        })
        .when_some(single_slot_hint, |el, hint| {
            el.child(
                div()
                    .absolute()
                    .bottom(px(12.0))
                    .left(px(12.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(rgba(0x0f172add))
                    .border_1()
                    .border_color(rgba(0x38bdf866))
                    .text_size(px(11.5))
                    .text_color(rgb(0xe2e8f0))
                    .child(hint),
            )
        })
        .when_some(computing_text, |el, text| {
            el.child(
                div()
                    .absolute()
                    .bottom(px(10.0))
                    .right(px(10.0))
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(8.0))
                    .bg(rgba(0x0f172ae0))
                    .border_1()
                    .border_color(rgba(0x06b6d488))
                    .text_size(px(11.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(0xf8fafc))
                    .child(text),
            )
        })
}

fn floating_pill(text: SharedString, dot_color: Hsla) -> gpui::Div {
    div()
        .absolute()
        .flex()
        .items_center()
        .gap(px(6.0))
        .px(px(9.0))
        .py(px(4.0))
        .rounded(px(6.0))
        .bg(rgba(0x0f172ad8))
        .border_1()
        .border_color(rgba(0x47556988))
        .text_size(px(11.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(rgb(0xf8fafc))
        .child(div().w(px(7.0)).h(px(7.0)).rounded(px(4.0)).bg(dot_color))
        .child(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jump_to_rect_centers_target_and_clamps_zoom() {
        let mut st = CompareCanvasState::default();
        st.last_bounds
            .set(Some(Bounds::new(point(px(0.0), px(0.0)), size(px(1000.0), px(600.0)))));
        let rect = DiffRect {
            x: 800,
            y: 100,
            w: 40,
            h: 40,
            diff_pixels: 200,
        };
        st.jump_to_rect(rect, (1000, 1000), DiffMode::RedBlue);
        assert!(!st.is_fit);
        assert!(st.zoom_factor >= 1.0 && st.zoom_factor <= 6.0);
        // Center of rect is (820, 120), image center is (500, 500) -> pan_x negative, pan_y positive
        assert!((st.pan_x - (500.0 - 820.0) * st.zoom_factor).abs() < 0.01);
        assert!((st.pan_y - (500.0 - 120.0) * st.zoom_factor).abs() < 0.01);
    }

    #[test]
    fn visible_image_rect_and_minimap_pan_are_consistent() {
        let mut st = CompareCanvasState::default();
        st.last_bounds
            .set(Some(Bounds::new(point(px(0.0), px(0.0)), size(px(800.0), px(600.0)))));
        st.set_zoom(2.0);
        st.center_on_image_point(300.0, 200.0, (1000, 800), DiffMode::RedBlue, false);
        assert!(!st.is_fit);
        let (x0, y0, x1, y1) = st.visible_image_rect((1000, 800), DiffMode::RedBlue);
        let mid_x = (x0 + x1) * 0.5;
        let mid_y = (y0 + y1) * 0.5;
        assert!((mid_x - 300.0).abs() < 1.0, "expected center x ~300, got {mid_x}");
        assert!((mid_y - 200.0).abs() < 1.0, "expected center y ~200, got {mid_y}");
        assert!((x1 - x0 - 400.0).abs() < 1.0);
        assert!((y1 - y0 - 300.0).abs() < 1.0);
    }
}
