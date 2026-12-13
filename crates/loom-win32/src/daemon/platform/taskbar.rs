use std::{ffi::c_void, mem::size_of, sync::Once};

use loom_config::taskbar::TaskbarStyle;
use windows::{
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            LibraryLoader::{GetModuleHandleW, GetProcAddress},
        },
        UI::{
            Shell::{ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage},
            WindowsAndMessaging::{EnumWindows, GetClassNameW, RegisterWindowMessageW},
        },
    },
    core::{BOOL, w},
};

const PRIMARY_CLASS: &str = "Shell_TrayWnd";
const SECONDARY_CLASS: &str = "Shell_SecondaryTrayWnd";
const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_DISABLED: u32 = 0;
const ACCENT_FLAG_DRAW_ALL_BORDERS: u32 = 2;

/// Undocumented `ACCENT_POLICY` consumed by `SetWindowCompositionAttribute`.
#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    /// `0xAABBGGRR`.
    gradient_color: u32,
    animation_id: u32,
}

/// Undocumented `WINDOWCOMPOSITIONATTRIBDATA`.
#[repr(C)]
struct CompositionAttribData {
    attribute: u32,
    data: *mut c_void,
    size: usize,
}

type SetWindowCompositionAttribute =
    unsafe extern "system" fn(HWND, *mut CompositionAttribData) -> BOOL;

#[derive(Clone, Copy)]
struct Applied {
    style: TaskbarStyle,
    rgba: u32,
    hide: bool,
}

pub(crate) struct Taskbars {
    set_attribute: Option<SetWindowCompositionAttribute>,
    applied: Option<Applied>,
    original_state: Option<u32>,
    translucent_tb: bool,
    warned: Once,
}

pub(crate) fn taskbar_created_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }
}

impl Taskbars {
    pub(crate) fn new() -> Self {
        Self {
            set_attribute: load_set_attribute(),
            applied: None,
            original_state: None,
            translucent_tb: false,
            warned: Once::new(),
        }
    }

    pub(crate) fn apply(&mut self, style: TaskbarStyle, rgba: u32, hide: bool) {
        self.applied = Some(Applied { style, rgba, hide });
        self.refresh();
    }

    pub(crate) fn on_taskbar_created(&mut self) {
        self.refresh();
    }

    pub(crate) fn restore(&mut self) {
        let Some(applied) = self.applied.take() else {
            return;
        };
        if self.translucent_tb {
            return;
        }
        self.set_accent(TaskbarStyle::Normal, 0);
        if applied.hide {
            self.restore_auto_hide();
        }
    }

    fn refresh(&mut self) {
        let Some(applied) = self.applied else {
            return;
        };
        self.translucent_tb = process_running("TranslucentTB.exe");
        if self.translucent_tb {
            self.warned.call_once(|| {
                log::info!("TranslucentTB is running; leaving the taskbar alone");
            });
            return;
        }
        self.set_accent(applied.style, applied.rgba);
        if applied.hide {
            self.hide_taskbar();
        } else {
            self.restore_auto_hide();
        }
    }

    fn set_accent(&self, style: TaskbarStyle, rgba: u32) {
        let Some(set_attribute) = self.set_attribute else {
            return;
        };
        let state = style.accent_state();
        for hwnd in taskbar_windows() {
            let mut policy = AccentPolicy {
                accent_state: state,
                accent_flags: if state == ACCENT_DISABLED {
                    0
                } else {
                    ACCENT_FLAG_DRAW_ALL_BORDERS
                },
                gradient_color: rgba,
                animation_id: 0,
            };
            let mut data = CompositionAttribData {
                attribute: WCA_ACCENT_POLICY,
                data: (&raw mut policy).cast(),
                size: size_of::<AccentPolicy>(),
            };
            if !unsafe { set_attribute(hwnd, &mut data) }.as_bool() {
                log::debug!("SetWindowCompositionAttribute failed for taskbar {hwnd:?}");
            }
        }
    }

    fn hide_taskbar(&mut self) {
        let current = query_app_bar_state();
        self.original_state.get_or_insert(current);
        if current & ABS_AUTOHIDE == 0 {
            set_app_bar_state(current | ABS_AUTOHIDE);
        }
    }

    fn restore_auto_hide(&mut self) {
        // A saved state of 0 (auto-hide off, the usual case) must be written back too.
        if let Some(original) = self.original_state.take() {
            set_app_bar_state(original);
        }
    }
}

impl Drop for Taskbars {
    fn drop(&mut self) {
        self.restore();
    }
}

fn app_bar_data() -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        ..Default::default()
    }
}

/// The taskbar's current auto-hide / always-on-top flags.
fn query_app_bar_state() -> u32 {
    let mut data = app_bar_data();
    // SAFETY: `data` is a valid, sized APPBARDATA that lives for the call.
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) as u32 }
}

/// Writes the taskbar flags, including 0 (auto-hide off).
fn set_app_bar_state(state: u32) {
    let mut data = app_bar_data();
    data.lParam = LPARAM(state as isize);
    // SAFETY: as above; ABM_SETSTATE reads lParam only.
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
}

fn load_set_attribute() -> Option<SetWindowCompositionAttribute> {
    let user32 = unsafe { GetModuleHandleW(w!("user32.dll")) }.ok()?;
    let proc =
        unsafe { GetProcAddress(user32, windows::core::s!("SetWindowCompositionAttribute")) }?;
    Some(unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, SetWindowCompositionAttribute>(
            proc,
        )
    })
}

fn taskbar_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let found = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
        let mut class = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, &mut class) };
        let class = String::from_utf16_lossy(&class[..len.max(0) as usize]);
        if class == PRIMARY_CLASS || class == SECONDARY_CLASS {
            found.push(hwnd);
        }
        true.into()
    }
    let mut found = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut found) as isize)) };
    found
}

fn process_running(name: &str) -> bool {
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return false;
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut running = false;
    let mut next = unsafe { Process32FirstW(snapshot, &mut entry) };
    while next.is_ok() {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case(name) {
            running = true;
            break;
        }
        next = unsafe { Process32NextW(snapshot, &mut entry) };
    }
    let _ = unsafe { CloseHandle(snapshot) };
    running
}
