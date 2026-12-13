//! A click-through focus ring for widths DWM cannot draw natively.

use loom_core::{Rect, WindowId};
use windows::{
    Win32::{
        Foundation::{COLORREF, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::{
                BeginPaint, CombineRgn, CreateRoundRectRgn, DC_BRUSH, DeleteObject, EndPaint,
                FillRect, GetStockObject, HBRUSH, InvalidateRect, PAINTSTRUCT, RGN_DIFF,
                SetDCBrushColor, SetWindowRgn,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForWindow,
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, GWL_EXSTYLE, GWLP_USERDATA,
                GetWindowLongPtrW, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, IsIconic,
                IsWindowVisible, LWA_ALPHA, RegisterClassW, SW_HIDE, SWP_NOACTIVATE,
                SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
                ShowWindow, WM_PAINT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
            },
        },
    },
    core::{Error, Result, w},
};

use super::{monitors, windows as managed};

#[derive(Default)]
pub(super) struct Border(Option<Ring>, super::events::RingHook);

impl Border {
    pub fn sync(&mut self, target: Option<(WindowId, u32, i32)>) {
        self.place(target);
        self.1.track(
            self.0
                .as_ref()
                .and_then(|ring| ring.shown.map(|shown| shown.0)),
        );
    }

    fn place(&mut self, target: Option<(WindowId, u32, i32)>) {
        let geometry = target.and_then(|(id, color, width)| {
            let hwnd = managed::hwnd(id);
            let mut frame = RECT::default();
            // SAFETY: HWNDs are opaque; DWM writes one RECT into the declared buffer.
            let (width, radius, topmost) = unsafe {
                if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                    return None;
                }
                DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    (&raw mut frame).cast(),
                    size_of::<RECT>() as u32,
                )
                .ok()?;
                let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
                let topmost = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
                (
                    (width as f32 * scale).round() as i32,
                    (8.0 * scale).round() as i32,
                    topmost,
                )
            };
            let rect = monitors::rect(frame);
            (rect.w > 2 * width && rect.h > 2 * width)
                .then_some((id, rect, width, radius, color, topmost))
        });
        let Some((id, rect, width, radius, color, topmost)) = geometry else {
            if let Some(ring) = &mut self.0 {
                ring.hide();
            }
            return;
        };
        if self.0.is_none() {
            match Ring::create() {
                Ok(ring) => self.0 = Some(ring),
                Err(error) => {
                    log::debug!("could not create focus ring: {error}");
                    return;
                }
            }
        }
        let Some(ring) = &mut self.0 else { return };
        if let Err(error) = ring.place(id, rect, width, radius, color, topmost) {
            ring.hide();
            log::debug!("could not position focus ring: {error}");
        }
    }
}

struct Ring {
    hwnd: HWND,
    shown: Option<(WindowId, Rect, bool)>,
    shape: Option<(i32, i32, i32, i32)>,
    color: Option<u32>,
}

impl Ring {
    fn create() -> Result<Self> {
        // SAFETY: The class and callback are static. This thread owns the created HWND.
        unsafe {
            let class = w!("LoomwmFocusRing");
            let instance = GetModuleHandleW(None)?.into();
            if RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpszClassName: class,
                lpfnWndProc: Some(paint),
                ..Default::default()
            }) == 0
            {
                let error = Error::from_thread();
                if error.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                    return Err(error);
                }
            }
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class,
                w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?;
            let ring = Self {
                hwnd,
                shown: None,
                shape: None,
                color: None,
            };
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            Ok(ring)
        }
    }

    fn place(
        &mut self,
        id: WindowId,
        rect: Rect,
        width: i32,
        radius: i32,
        color: u32,
        topmost: bool,
    ) -> Result<()> {
        let shape = (rect.w, rect.h, width, radius);
        // SAFETY: The overlay belongs to this thread. A successful SetWindowRgn transfers
        // ownership of the outer region to Windows; all other allocated GDI regions are freed here.
        unsafe {
            if self.shape != Some(shape) {
                let ellipse = (2 * radius).min(rect.w).min(rect.h);
                let inner_ellipse = (ellipse - 2 * width).max(1);
                let outer = CreateRoundRectRgn(0, 0, rect.w + 1, rect.h + 1, ellipse, ellipse);
                let inner = CreateRoundRectRgn(
                    width,
                    width,
                    rect.w - width + 1,
                    rect.h - width + 1,
                    inner_ellipse,
                    inner_ellipse,
                );
                let ok = !outer.is_invalid()
                    && !inner.is_invalid()
                    && CombineRgn(Some(outer), Some(outer), Some(inner), RGN_DIFF).0 != 0
                    && SetWindowRgn(self.hwnd, Some(outer), true) != 0;
                if !inner.is_invalid() {
                    let _ = DeleteObject(inner.into());
                }
                if !ok {
                    if !outer.is_invalid() {
                        let _ = DeleteObject(outer.into());
                    }
                    return Err(Error::from_thread());
                }
                self.shape = Some(shape);
            }
            if self.color != Some(color) {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, color as isize);
                let _ = InvalidateRect(Some(self.hwnd), None, false);
                self.color = Some(color);
            }
            if self.shown != Some((id, rect, topmost)) {
                if !topmost
                    && GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0
                {
                    SetWindowPos(
                        self.hwnd,
                        Some(HWND_NOTOPMOST),
                        rect.x,
                        rect.y,
                        rect.w,
                        rect.h,
                        SWP_NOACTIVATE,
                    )?;
                }
                SetWindowPos(
                    self.hwnd,
                    Some(if topmost { HWND_TOPMOST } else { HWND_TOP }),
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )?;
                self.shown = Some((id, rect, topmost));
            }
        }
        Ok(())
    }

    fn hide(&mut self) {
        if self.shown.take().is_some() {
            // SAFETY: This thread owns the overlay window.
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }
}

impl Drop for Ring {
    fn drop(&mut self) {
        // SAFETY: This is the unique owner on the creating thread.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

unsafe extern "system" fn paint(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: The window procedure is called by Win32. The paint buffer is valid for both calls.
    unsafe {
        if message == WM_PAINT {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            if !dc.is_invalid() {
                let color = COLORREF(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as u32);
                SetDCBrushColor(dc, color);
                FillRect(dc, &paint.rcPaint, HBRUSH(GetStockObject(DC_BRUSH).0));
            }
            let _ = EndPaint(hwnd, &paint);
            LRESULT(0)
        } else {
            DefWindowProcW(hwnd, message, wp, lp)
        }
    }
}
