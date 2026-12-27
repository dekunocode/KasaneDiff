#![cfg_attr(not(test), windows_subsystem = "windows")]

mod diff_engine;
mod folder_diff;
mod html_report;
mod i18n;
mod loader;
mod pdf_runtime;
mod sample_pair;
mod sendto;
mod settings;
mod ui;
#[cfg(not(feature = "offline"))]
mod updater;
mod win32;

use std::path::PathBuf;

use gpui::{
    App, Bounds, TitlebarOptions, Window, WindowBounds, WindowOptions, point, prelude::*, px, size,
};
use gpui_platform::application;

use crate::i18n::Texts;
use crate::settings::{
    DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
    StoredWindowBounds, load_settings, resolve_window_bounds,
};
use crate::ui::app_view::{self, KasaneDiffView};

fn capture_window_bounds(window: &Window) -> StoredWindowBounds {
    let (b, maximized) = match window.window_bounds() {
        WindowBounds::Maximized(b) => (b, true),
        WindowBounds::Windowed(b) | WindowBounds::Fullscreen(b) => (b, false),
    };
    StoredWindowBounds {
        x: f32::from(b.origin.x).round() as i32,
        y: f32::from(b.origin.y).round() as i32,
        width: f32::from(b.size.width).round().max(1.0) as u32,
        height: f32::from(b.size.height).round().max(1.0) as u32,
        maximized,
    }
}

fn main() {
    #[cfg(not(feature = "offline"))]
    updater::cleanup_old_binary();

    // Accept both files and folders from CLI / Explorer "Send to"
    let cli_paths: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|p| p.is_file() || p.is_dir())
        .collect();

    let initial_settings = load_settings();
    let initial_title = Texts::new(initial_settings.language).window_title().to_string();

    application().run(move |cx: &mut App| {
        ui::text_input::register_key_bindings(cx);
        ui::command_palette::register_key_bindings(cx);
        app_view::register_key_bindings(cx);

        let displays: Vec<(f32, f32, f32, f32)> = cx
            .displays()
            .into_iter()
            .map(|d| {
                let b = d.bounds();
                (
                    f32::from(b.origin.x),
                    f32::from(b.origin.y),
                    f32::from(b.size.width),
                    f32::from(b.size.height),
                )
            })
            .collect();

        let window_bounds =
            if let Some(sb) = resolve_window_bounds(initial_settings.window_bounds, &displays) {
                let rect = Bounds::new(
                    point(px(sb.x as f32), px(sb.y as f32)),
                    size(px(sb.width as f32), px(sb.height as f32)),
                );
                if sb.maximized {
                    WindowBounds::Maximized(rect)
                } else {
                    WindowBounds::Windowed(rect)
                }
            } else {
                WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(DEFAULT_WINDOW_WIDTH), px(DEFAULT_WINDOW_HEIGHT)),
                    cx,
                ))
            };

        let settings_for_view = initial_settings.clone();
        let cli_for_view = cli_paths.clone();

        cx.open_window(
            WindowOptions {
                window_bounds: Some(window_bounds),
                window_min_size: Some(size(px(MIN_WINDOW_WIDTH), px(MIN_WINDOW_HEIGHT))),
                titlebar: Some(TitlebarOptions {
                    title: Some(initial_title.into()),
                    ..Default::default()
                }),
                is_resizable: true,
                is_minimizable: true,
                ..Default::default()
            },
            move |window, cx| {
                if let Some(hwnd) = win32::extract_hwnd(window) {
                    win32::set_window_icon_from_resource(hwnd);
                }
                let view = cx.new(|cx| {
                    KasaneDiffView::new(window, cx, settings_for_view, cli_for_view)
                });
                let view_for_close = view.clone();
                window.on_window_should_close(cx, move |window, cx| {
                    let bounds = capture_window_bounds(window);
                    view_for_close.update(cx, |v, _| {
                        v.shutdown_and_save(bounds);
                    });
                    true
                });
                view
            },
        )
        .detach_and_log_err(cx);

        cx.activate(true);
    });
}
