use std::num::NonZeroIsize;
use std::path::PathBuf;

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

#[derive(Debug, Clone)]
pub enum ClipboardPayload {
    Image(RgbaImage),
    Files(Vec<PathBuf>),
}

fn extract_masked_channel(word: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max_val = mask >> shift;
    if max_val == 0 {
        return 0;
    }
    let v = (word & mask) >> shift;
    if max_val == 255 {
        v as u8
    } else {
        ((v as u64 * 255 + (max_val as u64 / 2)) / max_val as u64) as u8
    }
}

/// Decodes Windows `CF_DIB` / `CF_DIBV5` bytes (24-bit or 32-bit, bottom-up or top-down,
/// `BI_RGB` or `BI_BITFIELDS`) into an `RgbaImage`.
pub fn parse_cf_dib_bytes(bytes: &[u8]) -> Result<RgbaImage, String> {
    if bytes.len() < 40 {
        return Err("Clipboard DIB header is too short.".into());
    }
    let header_size = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
    if header_size < 40 || header_size > bytes.len() {
        return Err(format!("Unsupported clipboard DIB header size: {header_size}"));
    }
    let width_i = i32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let height_i = i32::from_le_bytes(bytes[8..12].try_into().unwrap());
    if width_i <= 0 || height_i == 0 {
        return Err("Clipboard DIB has invalid dimensions.".into());
    }
    let width = width_i as u32;
    let height = height_i.unsigned_abs();
    let top_down = height_i < 0;
    if width > 16384 || height > 16384 || (width as u64) * (height as u64) > 64_000_000 {
        return Err(format!("Clipboard image is too large ({width}x{height})."));
    }

    let bit_count = u16::from_le_bytes(bytes[14..16].try_into().unwrap());
    let compression = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    let clr_used = u32::from_le_bytes(bytes[32..36].try_into().unwrap()) as usize;

    const BI_RGB: u32 = 0;
    const BI_BITFIELDS: u32 = 3;

    if bit_count != 24 && bit_count != 32 {
        return Err(format!(
            "Unsupported clipboard DIB bit depth: {bit_count}-bit (expected 24 or 32-bit)."
        ));
    }
    if compression != BI_RGB && !(compression == BI_BITFIELDS && bit_count == 32) {
        return Err(format!(
            "Unsupported clipboard DIB compression: {compression}."
        ));
    }

    let (r_mask, g_mask, b_mask, a_mask, extra_mask_bytes) = if compression == BI_BITFIELDS {
        let mask_start = 40usize;
        if bytes.len() < mask_start + 12 {
            return Err("Clipboard DIB is truncated before bitfield masks.".into());
        }
        let rm = u32::from_le_bytes(bytes[mask_start..mask_start + 4].try_into().unwrap());
        let gm = u32::from_le_bytes(bytes[mask_start + 4..mask_start + 8].try_into().unwrap());
        let bm = u32::from_le_bytes(bytes[mask_start + 8..mask_start + 12].try_into().unwrap());
        let am = if header_size >= 56 {
            u32::from_le_bytes(bytes[52..56].try_into().unwrap())
        } else {
            0
        };
        let extra = if header_size == 40 { 12 } else { 0 };
        (rm, gm, bm, am, extra)
    } else {
        (0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000, 0)
    };

    let palette_bytes = clr_used.saturating_mul(4);
    let pixel_offset = header_size
        .checked_add(extra_mask_bytes)
        .and_then(|v| v.checked_add(palette_bytes))
        .ok_or_else(|| "Clipboard DIB offset overflow.".to_string())?;

    let row_bytes = if bit_count == 32 {
        (width as usize) * 4
    } else {
        ((width as usize) * 3).div_ceil(4) * 4
    };
    let needed = pixel_offset
        .checked_add(row_bytes.saturating_mul(height as usize))
        .ok_or_else(|| "Clipboard DIB size overflow.".to_string())?;
    if bytes.len() < needed {
        return Err("Clipboard DIB pixel buffer is truncated.".into());
    }

    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    let mut any_nonzero_alpha = false;

    for dst_y in 0..height as usize {
        let src_y = if top_down {
            dst_y
        } else {
            (height as usize) - 1 - dst_y
        };
        let src_row = &bytes[pixel_offset + src_y * row_bytes..pixel_offset + (src_y + 1) * row_bytes];
        let dst_row = &mut rgba[dst_y * (width as usize) * 4..(dst_y + 1) * (width as usize) * 4];

        if bit_count == 24 {
            for x in 0..width as usize {
                let si = x * 3;
                let di = x * 4;
                dst_row[di] = src_row[si + 2];
                dst_row[di + 1] = src_row[si + 1];
                dst_row[di + 2] = src_row[si];
                dst_row[di + 3] = 255;
            }
            any_nonzero_alpha = true;
        } else if compression == BI_BITFIELDS {
            for x in 0..width as usize {
                let si = x * 4;
                let di = x * 4;
                let word = u32::from_le_bytes(src_row[si..si + 4].try_into().unwrap());
                dst_row[di] = extract_masked_channel(word, r_mask);
                dst_row[di + 1] = extract_masked_channel(word, g_mask);
                dst_row[di + 2] = extract_masked_channel(word, b_mask);
                let a = if a_mask != 0 {
                    extract_masked_channel(word, a_mask)
                } else {
                    255
                };
                if a != 0 {
                    any_nonzero_alpha = true;
                }
                dst_row[di + 3] = a;
            }
        } else {
            for x in 0..width as usize {
                let si = x * 4;
                let di = x * 4;
                dst_row[di] = src_row[si + 2];
                dst_row[di + 1] = src_row[si + 1];
                dst_row[di + 2] = src_row[si];
                let a = src_row[si + 3];
                if a != 0 {
                    any_nonzero_alpha = true;
                }
                dst_row[di + 3] = a;
            }
        }
    }

    // Many Windows apps (Snipping Tool / Paint / GDI) leave alpha=0 on 32-bit BI_RGB DIBs.
    if bit_count == 32 && !any_nonzero_alpha {
        for px in rgba.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
    }

    RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "Failed to construct image from clipboard DIB.".to_string())
}

/// Decodes Windows `CF_HDROP` (`DROPFILES` struct + double-null-terminated path list).
pub fn parse_cf_hdrop_bytes(bytes: &[u8]) -> Result<Vec<PathBuf>, String> {
    if bytes.len() < 20 {
        return Err("Clipboard CF_HDROP payload is too short.".into());
    }
    let p_files = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
    let f_wide = u32::from_le_bytes(bytes[16..20].try_into().unwrap()) != 0;
    if p_files < 20 || p_files >= bytes.len() {
        return Err("Clipboard CF_HDROP has invalid file list offset.".into());
    }
    let data = &bytes[p_files..];
    let mut out = Vec::new();

    if f_wide {
        let mut cur = Vec::new();
        for &chunk in data.as_chunks::<2>().0 {
            let code = u16::from_le_bytes(chunk);
            if code == 0 {
                if cur.is_empty() {
                    break;
                }
                out.push(PathBuf::from(String::from_utf16_lossy(&cur)));
                cur.clear();
            } else {
                cur.push(code);
            }
        }
        if !cur.is_empty() {
            out.push(PathBuf::from(String::from_utf16_lossy(&cur)));
        }
    } else {
        for part in data.split(|&b| b == 0) {
            if part.is_empty() {
                break;
            }
            out.push(PathBuf::from(String::from_utf8_lossy(part).into_owned()));
        }
    }

    Ok(out)
}

/// Reads either copied file paths (`CF_HDROP`) or a bitmap image (`CF_DIB` / `CF_DIBV5`)
/// from the Windows clipboard.
pub fn read_clipboard_payload() -> Result<ClipboardPayload, String> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::{HGLOBAL, HWND};
        use windows::Win32::System::DataExchange::{
            CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        };
        use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

        const CF_DIB: u32 = 8;
        const CF_HDROP: u32 = 15;
        const CF_DIBV5: u32 = 17;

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

        let copy_format_bytes = |fmt: u32| -> Option<Vec<u8>> {
            unsafe {
                if IsClipboardFormatAvailable(fmt).is_err() {
                    return None;
                }
                let handle = GetClipboardData(fmt).ok()?;
                let hmem = HGLOBAL(handle.0);
                let size = GlobalSize(hmem);
                if size == 0 {
                    return None;
                }
                let ptr = GlobalLock(hmem);
                if ptr.is_null() {
                    return None;
                }
                let slice = std::slice::from_raw_parts(ptr.cast::<u8>(), size);
                let copied = slice.to_vec();
                let _ = GlobalUnlock(hmem);
                Some(copied)
            }
        };

        if let Some(hdrop_bytes) = copy_format_bytes(CF_HDROP) {
            let paths = parse_cf_hdrop_bytes(&hdrop_bytes)?;
            if !paths.is_empty() {
                return Ok(ClipboardPayload::Files(paths));
            }
        }

        if let Some(dib_bytes) = copy_format_bytes(CF_DIB) {
            let img = parse_cf_dib_bytes(&dib_bytes)?;
            return Ok(ClipboardPayload::Image(img));
        }

        if let Some(dibv5_bytes) = copy_format_bytes(CF_DIBV5) {
            let img = parse_cf_dib_bytes(&dibv5_bytes)?;
            return Ok(ClipboardPayload::Image(img));
        }

        Err("No image or file found in clipboard.".into())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Clipboard paste is only supported on Windows.".into())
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

        // Roundtrip parse_cf_dib_bytes -> exact RGBA pixels (with transparent composited to white)
        let decoded = parse_cf_dib_bytes(&dib).unwrap();
        assert_eq!(decoded.dimensions(), (2, 2));
        assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(decoded.get_pixel(1, 0).0, [0, 255, 0, 255]);
        assert_eq!(decoded.get_pixel(0, 1).0, [0, 0, 255, 255]);
        assert_eq!(decoded.get_pixel(1, 1).0, [255, 255, 255, 255]);
    }

    #[test]
    fn parse_cf_dib_handles_zero_alpha_and_24bit_top_down() {
        // 32-bit BI_RGB with alpha=0 (typical GDI screenshot) should become opaque (alpha=255)
        let mut img = RgbaImage::new(2, 1);
        img.put_pixel(0, 0, Rgba([10, 20, 30, 255]));
        img.put_pixel(1, 0, Rgba([40, 50, 60, 255]));
        let mut dib = build_cf_dib_bytes(&img).unwrap();
        dib[43] = 0;
        dib[47] = 0;
        let decoded = parse_cf_dib_bytes(&dib).unwrap();
        assert_eq!(decoded.get_pixel(0, 0).0, [10, 20, 30, 255]);
        assert_eq!(decoded.get_pixel(1, 0).0, [40, 50, 60, 255]);

        // 24-bit top-down DIB (width=1 -> 3 bytes + 1 padding byte per row, height=-2)
        let mut dib24 = Vec::new();
        dib24.extend_from_slice(&40u32.to_le_bytes());
        dib24.extend_from_slice(&1i32.to_le_bytes());
        dib24.extend_from_slice(&(-2i32).to_le_bytes());
        dib24.extend_from_slice(&1u16.to_le_bytes());
        dib24.extend_from_slice(&24u16.to_le_bytes());
        dib24.extend_from_slice(&0u32.to_le_bytes());
        dib24.extend_from_slice(&8u32.to_le_bytes());
        dib24.extend_from_slice(&[0u8; 16]);
        // Row 0 (top): B=10, G=20, R=30, pad=0
        dib24.extend_from_slice(&[10, 20, 30, 0]);
        // Row 1 (bottom): B=40, G=50, R=60, pad=0
        dib24.extend_from_slice(&[40, 50, 60, 0]);

        let decoded24 = parse_cf_dib_bytes(&dib24).unwrap();
        assert_eq!(decoded24.dimensions(), (1, 2));
        assert_eq!(decoded24.get_pixel(0, 0).0, [30, 20, 10, 255]);
        assert_eq!(decoded24.get_pixel(0, 1).0, [60, 50, 40, 255]);

        // 32-bit BI_BITFIELDS (40-byte header + 12-byte masks, bottom-up 1x1)
        let mut dib_bf = Vec::new();
        dib_bf.extend_from_slice(&40u32.to_le_bytes());
        dib_bf.extend_from_slice(&1i32.to_le_bytes());
        dib_bf.extend_from_slice(&1i32.to_le_bytes());
        dib_bf.extend_from_slice(&1u16.to_le_bytes());
        dib_bf.extend_from_slice(&32u16.to_le_bytes());
        dib_bf.extend_from_slice(&3u32.to_le_bytes()); // BI_BITFIELDS
        dib_bf.extend_from_slice(&4u32.to_le_bytes());
        dib_bf.extend_from_slice(&[0u8; 16]);
        dib_bf.extend_from_slice(&0x00FF_0000u32.to_le_bytes()); // R mask
        dib_bf.extend_from_slice(&0x0000_FF00u32.to_le_bytes()); // G mask
        dib_bf.extend_from_slice(&0x0000_00FFu32.to_le_bytes()); // B mask
        dib_bf.extend_from_slice(&0x0012_3456u32.to_le_bytes()); // pixel R=0x12, G=0x34, B=0x56
        let decoded_bf = parse_cf_dib_bytes(&dib_bf).unwrap();
        assert_eq!(decoded_bf.get_pixel(0, 0).0, [0x12, 0x34, 0x56, 255]);
    }

    #[test]
    fn parse_cf_hdrop_decodes_utf16_and_ansi_lists() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&20u32.to_le_bytes()); // pFiles
        buf.extend_from_slice(&[0u8; 12]); // pt + fNC
        buf.extend_from_slice(&1u32.to_le_bytes()); // fWide = TRUE
        for path in ["C:\\tmp\\revA.png", "C:\\tmp\\図面B.pdf"] {
            for u in path.encode_utf16().chain(std::iter::once(0)) {
                buf.extend_from_slice(&u.to_le_bytes());
            }
        }
        buf.extend_from_slice(&0u16.to_le_bytes()); // double-null terminator

        let paths = parse_cf_hdrop_bytes(&buf).unwrap();
        assert_eq!(
            paths,
            vec![
                PathBuf::from("C:\\tmp\\revA.png"),
                PathBuf::from("C:\\tmp\\図面B.pdf")
            ]
        );
    }
}
