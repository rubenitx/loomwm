use std::mem::size_of;

use loom_core::{MonitorId, MonitorInfo, Rect};
use windows::Win32::{
    Foundation::{LPARAM, RECT},
    Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
        MONITORINFOEXW, MonitorFromRect,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::{
            GetSystemMetrics, MONITORINFOF_PRIMARY, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
            SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        },
    },
};
use windows::core::BOOL;

use super::os_error;
use crate::Result;

pub(super) fn all() -> Result<Vec<MonitorInfo>> {
    let mut monitors = Vec::<(bool, MonitorInfo)>::new();
    // SAFETY: EnumDisplayMonitors invokes the callback synchronously with a live vector.
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut monitors as *mut _ as isize),
        )
    };
    if !ok.as_bool() || monitors.is_empty() {
        return Err(os_error("could not enumerate monitors"));
    }
    monitors.sort_by(|(primary_a, a), (primary_b, b)| {
        super::super::decisions::monitor_order((*primary_a, a.bounds), (*primary_b, b.bounds))
    });
    Ok(monitors.into_iter().map(|(_, monitor)| monitor).collect())
}

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    // SAFETY: all passes this vector as callback data for the duration of enumeration.
    let found = unsafe { &mut *(data.0 as *mut Vec<(bool, MonitorInfo)>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: cbSize declares the size of the full writable MONITORINFOEXW buffer.
    if unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) }.as_bool() {
        let end = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        found.push((
            info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            MonitorInfo {
                id: MonitorId(monitor.0 as usize as u64),
                name: String::from_utf16_lossy(&info.szDevice[..end]),
                bounds: rect(info.monitorInfo.rcMonitor),
                work_area: rect(info.monitorInfo.rcWork),
            },
        ));
    }
    true.into()
}

pub(super) fn dpi(id: MonitorId) -> u32 {
    let (mut x, mut y) = (0, 0);
    // SAFETY: Monitor IDs from EnumDisplayMonitors identify HMONITORs; both outputs are writable.
    let result = unsafe {
        GetDpiForMonitor(
            HMONITOR(id.0 as usize as _),
            MDT_EFFECTIVE_DPI,
            &mut x,
            &mut y,
        )
    };
    if result.is_ok() && x != 0 { x } else { 96 }
}

pub(super) fn screen() -> Rect {
    // SAFETY: GetSystemMetrics reads only the predefined virtual screen metrics.
    unsafe {
        Rect::new(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

pub(super) fn nearest_area(target: Rect) -> Rect {
    let target = RECT {
        left: target.x,
        top: target.y,
        right: target.x.saturating_add(target.w),
        bottom: target.y.saturating_add(target.h),
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the target rectangle and sized monitor info remain valid for both calls.
    if unsafe {
        GetMonitorInfoW(
            MonitorFromRect(&target, MONITOR_DEFAULTTONEAREST),
            &mut info,
        )
    }
    .as_bool()
    {
        rect(info.rcWork)
    } else {
        screen()
    }
}

pub(super) fn rect(rect: RECT) -> Rect {
    Rect::new(
        rect.left,
        rect.top,
        rect.right - rect.left,
        rect.bottom - rect.top,
    )
}
