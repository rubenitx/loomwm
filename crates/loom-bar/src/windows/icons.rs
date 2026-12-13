use std::{
    collections::{HashMap, VecDeque},
    ffi::c_void,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr,
    sync::Arc,
};

use gpui::{App, Image, ImageFormat, RenderImage};
use windows::{
    Win32::{
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
            DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, HGDIOBJ, SelectObject,
        },
        UI::{
            Shell::ExtractIconExW,
            WindowsAndMessaging::{
                DI_NORMAL, DestroyIcon, DrawIconEx, HICON, PrivateExtractIconsW,
            },
        },
    },
    core::PCWSTR,
};

use crate::bmp;

const ICON_SIZE: i32 = 32;
const PIXEL_BYTES: usize = ICON_SIZE as usize * ICON_SIZE as usize * 4;

const MAX_ICONS: usize = 256;

#[derive(Default)]
pub(super) struct Icons {
    images: HashMap<PathBuf, Option<Arc<RenderImage>>>,
    insertion_order: VecDeque<PathBuf>,
}

impl Icons {
    pub(super) fn get(&mut self, path: &Path, cx: &mut App) -> Option<Arc<RenderImage>> {
        if path.as_os_str().is_empty() {
            return None;
        }
        if let Some(image) = self.images.get(path) {
            return image.clone();
        }
        if self.images.len() == MAX_ICONS
            && let Some(oldest) = self.insertion_order.pop_front()
            && let Some(Some(image)) = self.images.remove(&oldest)
        {
            cx.defer(move |cx| cx.drop_image(image, None));
        }
        let image = extract(path).and_then(|image| image.to_image_data(cx.svg_renderer()).ok());
        self.insertion_order.push_back(path.to_owned());
        self.images.insert(path.to_owned(), image.clone());
        image
    }
}

struct Icon(HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyIcon(self.0);
        }
    }
}

fn extract(path: &Path) -> Option<Image> {
    let path: Vec<u16> = path.as_os_str().encode_wide().collect();
    if path.contains(&0) {
        return None;
    }
    let icon = load_icon(path)?;
    let mut black = draw_icon(&icon, 0)?;
    let white = draw_icon(&icon, 255)?;
    bmp::recover_alpha(&mut black, &white);
    let bytes = bmp::encode(ICON_SIZE as u32, ICON_SIZE as u32, &black)?;
    Some(Image::from_bytes(ImageFormat::Bmp, bytes))
}

fn load_icon(mut path: Vec<u16>) -> Option<Icon> {
    let mut icon = HICON::default();
    // Prefer a 32px resource; ExtractIconExW accepts paths beyond MAX_PATH.
    if path.len() < 260 {
        let mut filename = [0; 260];
        filename[..path.len()].copy_from_slice(&path);
        unsafe {
            PrivateExtractIconsW(
                &filename,
                0,
                ICON_SIZE,
                ICON_SIZE,
                Some(std::slice::from_mut(&mut icon)),
                None,
                0,
            );
        }
    }
    if icon.is_invalid() {
        path.push(0);
        unsafe { ExtractIconExW(PCWSTR(path.as_ptr()), 0, Some(&mut icon), None, 1) };
    }
    (!icon.is_invalid()).then(|| Icon(icon))
}

fn draw_icon(icon: &Icon, background: u8) -> Option<Vec<u8>> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: ICON_SIZE,
            biHeight: -ICON_SIZE,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    // The DIB owns its mapped pixels. Flush GDI before reading them, restore the DC's
    // old bitmap before deleting the DIB, and destroy both resources on every path.
    unsafe {
        let mut bits: *mut c_void = ptr::null_mut();
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let dc = CreateCompatibleDC(None);
        let bitmap = HGDIOBJ(bitmap.0);
        let result = if dc.is_invalid() || bits.is_null() {
            None
        } else {
            let previous = SelectObject(dc, bitmap);
            if previous.is_invalid() {
                None
            } else {
                bits.cast::<u8>().write_bytes(background, PIXEL_BYTES);
                let drawn = DrawIconEx(dc, 0, 0, icon.0, ICON_SIZE, ICON_SIZE, 0, None, DI_NORMAL);
                let flushed = GdiFlush().as_bool();
                let pixels = (drawn.is_ok() && flushed)
                    .then(|| std::slice::from_raw_parts(bits.cast::<u8>(), PIXEL_BYTES).to_vec());
                SelectObject(dc, previous);
                pixels
            }
        };
        if !dc.is_invalid() {
            let _ = DeleteDC(dc);
        }
        let _ = DeleteObject(bitmap);
        result
    }
}
