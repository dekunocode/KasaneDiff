use std::num::NonZeroIsize;

use image::RgbaImage;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, Win32WindowHandle, WindowHandle, WindowsDisplayHandle,
};

#[derive(Clone, Copy)]
pub struct HwndHandle(pub usize);

impl HasWindowHandle for HwndHandle {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let Some(hwnd) = NonZeroIsize::new(self.0 as isize) else {
            return Err(HandleError::Unavailable);
        };
        let handle = Win32WindowHandle::new(hwnd);
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

impl HasDisplayHandle for HwndHandle {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(unsafe {
            DisplayHandle::borrow_raw(RawDisplayHandle::Windows(WindowsDisplayHandle::new()))
        })
    }
}

pub fn extract_hwnd(window: &gpui::Window) -> Option<HwndHandle> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(HwndHandle(win32.hwnd.get() as usize)),
        _ => None,
    }
}

/// Applies the embedded resource icon (ID 1 in `resources/app.rc`) to the Win32 window.
pub fn set_window_icon_from_resource(hwnd: HwndHandle) {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, LoadImageW, SendMessageW,
            WM_SETICON,
        };
        use windows::core::PCWSTR;

        unsafe {
            let Ok(hinst) = GetModuleHandleW(PCWSTR::null()) else {
                return;
            };
            let icon_res = PCWSTR(std::ptr::without_provenance::<u16>(1));
            if let Ok(small) = LoadImageW(Some(hinst.into()), icon_res, IMAGE_ICON, 16, 16, LR_SHARED)
                && !small.is_invalid()
            {
                let _ = SendMessageW(
                    HWND(hwnd.0 as *mut _),
                    WM_SETICON,
                    Some(WPARAM(ICON_SMALL as usize)),
                    Some(LPARAM(small.0 as isize)),
                );
            }
            if let Ok(big) = LoadImageW(
                Some(hinst.into()),
                icon_res,
                IMAGE_ICON,
                32,
                32,
                LR_DEFAULTSIZE | LR_SHARED,
            ) && !big.is_invalid()
            {
                let _ = SendMessageW(
                    HWND(hwnd.0 as *mut _),
                    WM_SETICON,
                    Some(WPARAM(ICON_BIG as usize)),
                    Some(LPARAM(big.0 as isize)),
                );
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = hwnd;
}

/// Returns the current Windows user locale name (e.g. `"ja-JP"`, `"en-US"`).
pub fn system_locale_name() -> String {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Globalization::GetUserDefaultLocaleName;
        let mut buf = [0u16; 85];
        let len = unsafe { GetUserDefaultLocaleName(&mut buf) };
        if len > 1 {
            return String::from_utf16_lossy(&buf[..(len as usize - 1)]);
        }
    }
    std::env::var("LANG").unwrap_or_else(|_| "en-US".to_string())
}

/// Builds a standard 32-bit bottom-up Windows `CF_DIB` payload (`BITMAPINFOHEADER` + BGRA pixels)
/// with alpha composited over white so pasted images look crisp in chat/office apps.
pub fn build_cf_dib_bytes(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return Err("Cannot copy an empty image to clipboard.".into());
    }
    let header_size: u32 = 40;
    let pixel_bytes = (w as usize)
        .checked_mul(h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "Image dimensions overflow CF_DIB buffer.".to_string())?;
    let image_size_u32 = u32::try_from(pixel_bytes)
        .map_err(|_| "Image is too large for Windows CF_DIB clipboard format.".to_string())?;

    let mut out = Vec::with_capacity(header_size as usize + pixel_bytes);
    // BITMAPINFOHEADER (40 bytes, little-endian)
    out.extend_from_slice(&header_size.to_le_bytes()); // biSize
    out.extend_from_slice(&(w as i32).to_le_bytes()); // biWidth
    out.extend_from_slice(&(h as i32).to_le_bytes()); // biHeight (>0 = bottom-up DIB)
    out.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    out.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    out.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
    out.extend_from_slice(&image_size_u32.to_le_bytes()); // biSizeImage
    out.extend_from_slice(&3780i32.to_le_bytes()); // biXPelsPerMeter (~96 DPI)
    out.extend_from_slice(&3780i32.to_le_bytes()); // biYPelsPerMeter (~96 DPI)
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

    let raw = img.as_raw();
    let row_bytes = (w as usize) * 4;
    for y in (0..h as usize).rev() {
        let row = &raw[y * row_bytes..(y + 1) * row_bytes];
        for px in row.as_chunks::<4>().0 {
            let (r, g, b, a) = (px[0] as u32, px[1] as u32, px[2] as u32, px[3] as u32);
            let inv = 255 - a;
            let br = ((r * a + 255 * inv + 127) / 255) as u8;
            let bg = ((g * a + 255 * inv + 127) / 255) as u8;
            let bb = ((b * a + 255 * inv + 127) / 255) as u8;
            out.push(bb);
            out.push(bg);
            out.push(br);
            out.push(255);
        }
    }
    Ok(out)
}

/// Copies an `RgbaImage` directly to the Windows clipboard as `CF_DIB`.
pub fn copy_rgba_to_clipboard_cf_dib(img: &RgbaImage) -> Result<(), String> {
    let dib = build_cf_dib_bytes(img)?;
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
        use windows::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
        };
        use windows::Win32::System::Memory::{
            GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
        };

        const CF_DIB: u32 = 8;

        // Retry OpenClipboard briefly in case another app briefly holds the clipboard.
        let mut opened = false;
        for _ in 0..8 {
            if unsafe { OpenClipboard(Some(HWND(std::ptr::null_mut()))) }.is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        if !opened {
            return Err("Failed to open Windows clipboard (busy).".into());
        }

        struct ClipboardGuard;
        impl Drop for ClipboardGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = CloseClipboard();
                }
            }
        }
        let _guard = ClipboardGuard;

        unsafe {
            EmptyClipboard().map_err(|e| format!("EmptyClipboard failed: {e}"))?;
            let hmem = GlobalAlloc(GMEM_MOVEABLE, dib.len())
                .map_err(|e| format!("GlobalAlloc failed: {e}"))?;
            let ptr = GlobalLock(hmem);
            if ptr.is_null() {
                let _ = GlobalFree(Some(hmem));
                return Err("GlobalLock returned null.".into());
            }
            std::ptr::copy_nonoverlapping(dib.as_ptr(), ptr.cast::<u8>(), dib.len());
            let _ = GlobalUnlock(hmem);

            if let Err(err) = SetClipboardData(CF_DIB, Some(HANDLE(hmem.0))) {
                let _ = GlobalFree(Some(hmem));
                return Err(format!("SetClipboardData(CF_DIB) failed: {err}"));
            }
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = dib;
        Err("CF_DIB clipboard copy is only supported on Windows.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn build_cf_dib_bytes_encodes_bottom_up_bgra_and_header() {
        let mut img = RgbaImage::new(2, 2);
        // Top-left (0,0) = Red, Bottom-left (0,1) = Blue
        img.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        img.put_pixel(1, 0, Rgba([0, 255, 0, 255]));
        img.put_pixel(0, 1, Rgba([0, 0, 255, 255]));
        img.put_pixel(1, 1, Rgba([0, 0, 0, 0])); // transparent -> composited to white

        let dib = build_cf_dib_bytes(&img).unwrap();
        assert_eq!(dib.len(), 40 + 2 * 2 * 4);
        assert_eq!(u32::from_le_bytes(dib[0..4].try_into().unwrap()), 40);
        assert_eq!(i32::from_le_bytes(dib[4..8].try_into().unwrap()), 2);
        assert_eq!(i32::from_le_bytes(dib[8..12].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(dib[14..16].try_into().unwrap()), 32);

        // First stored row is bottom row (y=1): (0,1)=Blue -> BGRA [255, 0, 0, 255]
        assert_eq!(&dib[40..44], &[255, 0, 0, 255]);
        // (1,1)=transparent -> white BGRA [255, 255, 255, 255]
        assert_eq!(&dib[44..48], &[255, 255, 255, 255]);
        // Second stored row is top row (y=0): (0,0)=Red -> BGRA [0, 0, 255, 255]
        assert_eq!(&dib[48..52], &[0, 0, 255, 255]);
        // (1,0)=Green -> BGRA [0, 255, 0, 255]
        assert_eq!(&dib[52..56], &[0, 255, 0, 255]);
    }
}
