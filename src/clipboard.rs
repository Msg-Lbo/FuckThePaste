use std::{io::Cursor, mem::size_of, ptr, slice, thread, time::Duration};

use anyhow::{anyhow, bail, Result};
use image::{DynamicImage, ImageFormat, RgbaImage};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HANDLE, HWND},
    System::{
        DataExchange::{
            CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable,
            OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
        },
        Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE},
    },
    UI::Shell::{DragQueryFileW, DROPFILES},
};

use crate::models::{CapturedClip, ClipItem};

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const MAX_TEXT_BYTES: usize = 8 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 40 * 1024 * 1024;

struct ClipboardGuard;

impl ClipboardGuard {
    fn open(owner: HWND) -> Result<Self> {
        for _ in 0..12 {
            // SAFETY: owner is the live message window (or null for a one-shot test).
            if unsafe { OpenClipboard(owner) } != 0 {
                return Ok(Self);
            }
            thread::sleep(Duration::from_millis(15));
        }
        bail!("剪贴板正被其他程序占用，请稍后重试")
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        // SAFETY: this guard is only created after a successful OpenClipboard call.
        unsafe {
            CloseClipboard();
        }
    }
}

pub fn capture(owner: HWND) -> Result<Option<CapturedClip>> {
    let _clipboard = ClipboardGuard::open(owner)?;

    // Files are the most information-rich format for Explorer copies.
    // SAFETY: clipboard is open in this thread.
    if unsafe { IsClipboardFormatAvailable(CF_HDROP) } != 0 {
        if let Ok(files) = read_files() {
            if !files.is_empty() {
                return Ok(Some(CapturedClip::files(files)));
            }
        }
    }

    let png_id = wide_format_id("PNG");
    if png_id != 0 {
        if let Some(bytes) = read_format(png_id, MAX_IMAGE_BYTES) {
            if let Some(image) = normalize_png(&bytes) {
                return Ok(Some(image));
            }
        }
    }

    // SAFETY: clipboard is open in this thread.
    if unsafe { IsClipboardFormatAvailable(CF_DIB) } != 0 {
        if let Ok(bytes) = read_global_bytes(CF_DIB, MAX_IMAGE_BYTES) {
            if let Some(image) = image_from_dib(&bytes) {
                return Ok(Some(image));
            }
        }
    }

    // SAFETY: clipboard is open in this thread.
    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) } != 0 {
        if let Ok(bytes) = read_global_bytes(CF_UNICODETEXT, MAX_TEXT_BYTES) {
            let text = decode_wide_text(&bytes);
            if !text.is_empty() {
                let html = read_named_format("HTML Format", MAX_TEXT_BYTES);
                let rtf = read_named_format("Rich Text Format", MAX_TEXT_BYTES);
                return Ok(Some(CapturedClip::text(text, html, rtf)));
            }
        }
    }

    Ok(None)
}

pub fn write(owner: HWND, item: &ClipItem) -> Result<()> {
    let _clipboard = ClipboardGuard::open(owner)?;
    // SAFETY: clipboard is open in this thread.
    if unsafe { EmptyClipboard() } == 0 {
        bail!("无法清空剪贴板");
    }

    match item.kind.as_str() {
        "text" | "link" => {
            let text = item.content.as_deref().unwrap_or_default();
            set_global(CF_UNICODETEXT, &encode_wide_null(text))?;
            if let Some(html) = &item.html {
                set_named("HTML Format", html)?;
            }
            if let Some(rtf) = &item.rtf {
                set_named("Rich Text Format", rtf)?;
            }
        }
        "image" => {
            let png = item
                .image_png
                .as_deref()
                .ok_or_else(|| anyhow!("图片数据缺失"))?;
            set_named("PNG", png)?;
            if let Some(dib) = dib_from_png(png) {
                // A plain CF_DIB is understood by virtually every Windows app.
                set_global(CF_DIB, &dib)?;
            }
        }
        "files" => {
            if item.files.is_empty() {
                bail!("文件列表为空");
            }
            set_global(CF_HDROP, &make_hdrop(&item.files))?;
        }
        _ => bail!("不支持的剪贴板类型"),
    }
    Ok(())
}

fn read_format(format: u32, max_bytes: usize) -> Option<Vec<u8>> {
    read_global_bytes(format, max_bytes).ok()
}

fn read_named_format(name: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let id = wide_format_id(name);
    if id == 0 {
        None
    } else {
        read_format(id, max_bytes)
    }
}

fn read_global_bytes(format: u32, max_bytes: usize) -> Result<Vec<u8>> {
    // SAFETY: caller owns an open clipboard.
    let handle = unsafe { GetClipboardData(format) };
    if handle.is_null() {
        bail!("clipboard format unavailable");
    }
    global_bytes(handle, max_bytes)
}

fn global_bytes(handle: HANDLE, max_bytes: usize) -> Result<Vec<u8>> {
    // SAFETY: handle came from GetClipboardData or GlobalAlloc and remains valid
    // while the clipboard is open.
    let size = unsafe { GlobalSize(handle) };
    let len = size.min(max_bytes);
    if len == 0 {
        bail!("empty clipboard object");
    }
    // SAFETY: size was obtained from GlobalSize for this HGLOBAL.
    let ptr = unsafe { GlobalLock(handle) } as *const u8;
    if ptr.is_null() {
        bail!("cannot lock clipboard object");
    }
    // SAFETY: the locked range is valid for `len` bytes until GlobalUnlock.
    let bytes = unsafe { slice::from_raw_parts(ptr, len) }.to_vec();
    // SAFETY: matching unlock for GlobalLock above.
    unsafe {
        GlobalUnlock(handle);
    }
    Ok(bytes)
}

fn read_files() -> Result<Vec<String>> {
    // SAFETY: clipboard is open.
    let handle = unsafe { GetClipboardData(CF_HDROP) };
    if handle.is_null() {
        bail!("file list unavailable");
    }
    let hdrop = handle;
    // SAFETY: CF_HDROP data is an HDROP handle.
    let count = unsafe { DragQueryFileW(hdrop, u32::MAX, ptr::null_mut(), 0) };
    let mut files = Vec::with_capacity(count as usize);
    for index in 0..count {
        // SAFETY: querying length first avoids fixed path assumptions.
        let chars = unsafe { DragQueryFileW(hdrop, index, ptr::null_mut(), 0) } as usize;
        let mut buffer = vec![0u16; chars + 1];
        // SAFETY: buffer can hold the requested UTF-16 path and terminator.
        let copied =
            unsafe { DragQueryFileW(hdrop, index, buffer.as_mut_ptr(), buffer.len() as u32) };
        if copied > 0 {
            buffer.truncate(copied as usize);
            files.push(String::from_utf16_lossy(&buffer));
        }
    }
    Ok(files)
}

fn decode_wide_text(bytes: &[u8]) -> String {
    let words: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|w| u16::from_le_bytes(*w))
        .take_while(|w| *w != 0)
        .collect();
    String::from_utf16_lossy(&words)
}

fn normalize_png(bytes: &[u8]) -> Option<CapturedClip> {
    let image = image::load_from_memory(bytes).ok()?;
    let (width, height) = (image.width(), image.height());
    let mut png = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .ok()?;
    Some(CapturedClip::image(
        png,
        format!("图片  ·  {width} × {height}"),
    ))
}

fn image_from_dib(bytes: &[u8]) -> Option<CapturedClip> {
    let rgba = decode_dib(bytes)?;
    let (width, height) = (rgba.width(), rgba.height());
    let image = DynamicImage::ImageRgba8(rgba);
    let mut png = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .ok()?;
    Some(CapturedClip::image(
        png,
        format!("图片  ·  {width} × {height}"),
    ))
}

fn decode_dib(bytes: &[u8]) -> Option<RgbaImage> {
    if bytes.len() < 40 {
        return None;
    }
    let header_size = read_u32(bytes, 0)? as usize;
    if header_size < 40 || bytes.len() < header_size {
        return None;
    }
    let width = read_i32(bytes, 4)?;
    let raw_height = read_i32(bytes, 8)?;
    let planes = read_u16(bytes, 12)?;
    let bpp = read_u16(bytes, 14)? as usize;
    let compression = read_u32(bytes, 16)?;
    let colors_used = read_u32(bytes, 32)? as usize;
    if planes != 1 || width <= 0 || raw_height == 0 || !matches!(bpp, 8 | 24 | 32) {
        return None;
    }
    if !matches!(compression, 0 | 3) {
        return None;
    }
    let height = raw_height.unsigned_abs() as usize;
    let width = width as usize;
    if width.saturating_mul(height) > 100_000_000 {
        return None;
    }

    let mut offset = header_size;
    let mut masks: [u32; 4] = [0; 4];
    if compression == 3 {
        masks[0] = read_u32(bytes, 40)?;
        masks[1] = read_u32(bytes, 44)?;
        masks[2] = read_u32(bytes, 48)?;
        if header_size >= 56 {
            masks[3] = read_u32(bytes, 52)?;
            offset = header_size;
        } else if header_size == 40 {
            // A 40-byte BITMAPINFOHEADER with BI_BITFIELDS is followed by
            // exactly three masks. The next four bytes are already pixels.
            offset = 52;
        } else {
            // V2/V3 headers (52 bytes) embed the three RGB masks.
            offset = header_size;
        }
        if masks[0] == 0 || masks[1] == 0 || masks[2] == 0 {
            return None;
        }
    }

    let palette: Vec<[u8; 3]> = if bpp == 8 {
        let count = if colors_used == 0 {
            256
        } else {
            colors_used.min(256)
        };
        let palette_start = offset;
        offset += count * 4;
        let mut colors = Vec::with_capacity(count);
        for i in 0..count {
            let p = palette_start + i * 4;
            colors.push([*bytes.get(p + 2)?, *bytes.get(p + 1)?, *bytes.get(p)?]);
        }
        colors
    } else {
        Vec::new()
    };

    let stride = (width * bpp).div_ceil(32) * 4;
    let pixel_bytes = stride.checked_mul(height)?;
    if offset.checked_add(pixel_bytes)? > bytes.len() {
        return None;
    }
    let top_down = raw_height < 0;
    let mut out = RgbaImage::new(width as u32, height as u32);
    for y in 0..height {
        let source_y = if top_down { y } else { height - 1 - y };
        let row = offset + source_y * stride;
        for x in 0..width {
            let (r, g, b, a) = match bpp {
                8 => {
                    let index = *bytes.get(row + x)? as usize;
                    let c = palette.get(index)?;
                    (c[0], c[1], c[2], 255)
                }
                24 => {
                    let p = row + x * 3;
                    (*bytes.get(p + 2)?, *bytes.get(p + 1)?, *bytes.get(p)?, 255)
                }
                _ => {
                    let p = row + x * 4;
                    let pixel = [
                        *bytes.get(p)?,
                        *bytes.get(p + 1)?,
                        *bytes.get(p + 2)?,
                        *bytes.get(p + 3)?,
                    ];
                    if compression == 3 {
                        let r = mask_channel(u32::from_le_bytes(pixel), masks[0]);
                        let g = mask_channel(u32::from_le_bytes(pixel), masks[1]);
                        let b = mask_channel(u32::from_le_bytes(pixel), masks[2]);
                        let a = if masks[3] == 0 {
                            255
                        } else {
                            mask_channel(u32::from_le_bytes(pixel), masks[3])
                        };
                        (r, g, b, a)
                    } else {
                        (pixel[2], pixel[1], pixel[0], 255)
                    }
                }
            };
            out.put_pixel(x as u32, y as u32, image::Rgba([r, g, b, a]));
        }
    }
    Some(out)
}

fn mask_channel(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let bits = mask.count_ones();
    let value = (pixel & mask) >> shift;
    if bits >= 8 {
        (value >> (bits - 8)) as u8
    } else {
        ((value * 255) / ((1u32 << bits) - 1)) as u8
    }
}

fn dib_from_png(png: &[u8]) -> Option<Vec<u8>> {
    let rgba = image::load_from_memory(png).ok()?.to_rgba8();
    let width = rgba.width() as usize;
    let height = rgba.height() as usize;
    let stride = (width * 3 + 3) & !3;
    let size = 40usize.checked_add(stride.checked_mul(height)?)?;
    let mut dib = vec![0u8; size];
    dib[0..4].copy_from_slice(&40u32.to_le_bytes());
    dib[4..8].copy_from_slice(&(width as i32).to_le_bytes());
    dib[8..12].copy_from_slice(&(height as i32).to_le_bytes());
    dib[12..14].copy_from_slice(&1u16.to_le_bytes());
    dib[14..16].copy_from_slice(&24u16.to_le_bytes());
    dib[20..24].copy_from_slice(&((stride * height) as u32).to_le_bytes());
    for y in 0..height {
        let row = 40 + y * stride;
        for x in 0..width {
            let p = rgba.get_pixel(x as u32, (height - 1 - y) as u32).0;
            let a = p[3] as u16;
            let blend =
                |channel: u8| -> u8 { ((channel as u16 * a + 255 * (255 - a)) / 255) as u8 };
            let target = row + x * 3;
            dib[target] = blend(p[2]);
            dib[target + 1] = blend(p[1]);
            dib[target + 2] = blend(p[0]);
        }
    }
    Some(dib)
}

fn set_named(name: &str, bytes: &[u8]) -> Result<()> {
    let id = wide_format_id(name);
    if id == 0 {
        bail!("cannot register clipboard format {name}");
    }
    set_global(id, bytes)
}

fn set_global(format: u32, bytes: &[u8]) -> Result<()> {
    // SAFETY: GMEM_MOVEABLE allocates an HGLOBAL that can be handed to the
    // clipboard. Empty clipboard uses size 1 to avoid a null allocation.
    let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) };
    if handle.is_null() {
        bail!("无法为剪贴板分配内存");
    }
    // SAFETY: allocation succeeded and is at least bytes.len() bytes.
    let target = unsafe { GlobalLock(handle) } as *mut u8;
    if target.is_null() {
        // SAFETY: allocation succeeded and was not transferred.
        unsafe {
            GlobalFree(handle);
        }
        bail!("无法锁定剪贴板内存");
    }
    // SAFETY: source and freshly allocated destination do not overlap.
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
        GlobalUnlock(handle);
    }
    // SAFETY: clipboard is open and handle is a valid moveable HGLOBAL.
    let result = unsafe { SetClipboardData(format, handle) };
    if result.is_null() {
        // SAFETY: ownership was not transferred after a failed SetClipboardData.
        unsafe {
            GlobalFree(handle);
        }
        bail!("Windows 拒绝了剪贴板格式 {format}");
    }
    Ok(())
}

fn make_hdrop(files: &[String]) -> Vec<u8> {
    let mut data = Vec::new();
    let header = DROPFILES {
        pFiles: size_of::<DROPFILES>() as u32,
        pt: windows_sys::Win32::Foundation::POINT { x: 0, y: 0 },
        fNC: 0,
        fWide: 1,
    };
    // SAFETY: DROPFILES is a plain-old-data struct and the resulting byte view
    // is used only for reading.
    data.extend_from_slice(unsafe {
        slice::from_raw_parts(&header as *const _ as *const u8, size_of::<DROPFILES>())
    });
    for file in files {
        for word in file.encode_utf16() {
            data.extend_from_slice(&word.to_le_bytes());
        }
        data.extend_from_slice(&0u16.to_le_bytes());
    }
    // An additional null terminates the double-null UTF-16 list.
    data.extend_from_slice(&0u16.to_le_bytes());
    data
}

fn encode_wide_null(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity((text.len() + 1) * 2);
    for word in text.encode_utf16().chain(std::iter::once(0)) {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes
}

fn wide_format_id(name: &str) -> u32 {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: wide is a valid null-terminated string for this call.
    unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn read_i32(bytes: &[u8], offset: usize) -> Option<i32> {
    Some(i32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::{decode_dib, decode_wide_text, encode_wide_null};

    #[test]
    fn unicode_text_round_trip() {
        let bytes = encode_wide_null("剪贴板 ✓");
        assert_eq!(decode_wide_text(&bytes), "剪贴板 ✓");
    }

    #[test]
    fn decodes_bottom_up_24_bit_dib() {
        let mut dib = vec![0u8; 48];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib[8..12].copy_from_slice(&2i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        // Bottom row is blue (BGR 255,0,0), top row is red (BGR 0,0,255).
        dib[40..43].copy_from_slice(&[255, 0, 0]);
        dib[44..47].copy_from_slice(&[0, 0, 255]);
        let image = decode_dib(&dib).unwrap();
        assert_eq!(image.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(0, 1).0, [0, 0, 255, 255]);
    }

    #[test]
    fn decodes_bitfields_32_bit_dib_with_external_masks() {
        let mut dib = vec![0u8; 52 + 8];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib[16..20].copy_from_slice(&3u32.to_le_bytes());
        dib[40..44].copy_from_slice(&0x00ff0000u32.to_le_bytes());
        dib[44..48].copy_from_slice(&0x0000ff00u32.to_le_bytes());
        dib[48..52].copy_from_slice(&0x000000ffu32.to_le_bytes());
        dib[52..56].copy_from_slice(&[0, 0, 255, 255]);
        dib[56..60].copy_from_slice(&[0, 255, 0, 255]);
        let image = decode_dib(&dib).unwrap();
        assert_eq!(image.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [0, 255, 0, 255]);
    }
}
