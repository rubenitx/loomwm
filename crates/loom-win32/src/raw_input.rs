//! Device inventory for the local Input MCP tool.

use std::{io, mem::size_of};

use serde::Serialize;
use windows::Win32::UI::Input::{
    GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUTDEVICELIST, RIDI_DEVICENAME,
    RIM_TYPEKEYBOARD, RIM_TYPEMOUSE,
};

#[derive(Serialize)]
pub struct InputDevice {
    kind: &'static str,
    name: String,
}

pub fn list() -> io::Result<Vec<InputDevice>> {
    let size = size_of::<RAWINPUTDEVICELIST>() as u32;
    for _ in 0..3 {
        let mut count = 0;
        // SAFETY: null requests a count, and count points to a live u32.
        if unsafe { GetRawInputDeviceList(None, &mut count, size) } == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        if count == 0 {
            return Ok(vec![]);
        }
        let mut devices = vec![RAWINPUTDEVICELIST::default(); count as usize];
        // SAFETY: devices contains count writable, correctly aligned list entries.
        let found = unsafe { GetRawInputDeviceList(Some(devices.as_mut_ptr()), &mut count, size) };
        if found == u32::MAX {
            if count as usize > devices.len() {
                continue;
            }
            return Err(io::Error::last_os_error());
        }
        return Ok(devices
            .iter()
            .take(found as usize)
            .filter_map(device_name)
            .collect());
    }
    Err(io::Error::other(
        "the Raw Input device list changed while reading it; retry",
    ))
}

fn device_name(device: &RAWINPUTDEVICELIST) -> Option<InputDevice> {
    let kind = if device.dwType == RIM_TYPEKEYBOARD {
        "keyboard"
    } else if device.dwType == RIM_TYPEMOUSE {
        "mouse"
    } else {
        return None;
    };
    let mut chars = 0;
    // SAFETY: the first call only returns the size of the UTF-16 device name.
    let result =
        unsafe { GetRawInputDeviceInfoW(Some(device.hDevice), RIDI_DEVICENAME, None, &mut chars) };
    if result == u32::MAX || chars == 0 {
        return None;
    }
    let mut name = vec![0_u16; chars as usize];
    // SAFETY: RIDI_DEVICENAME measures the supplied buffer in UTF-16 code units.
    let result = unsafe {
        GetRawInputDeviceInfoW(
            Some(device.hDevice),
            RIDI_DEVICENAME,
            Some(name.as_mut_ptr().cast()),
            &mut chars,
        )
    };
    if result == u32::MAX {
        return None; // A device can disappear between enumeration and lookup.
    }
    let end = name
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(name.len());
    Some(InputDevice {
        kind,
        name: String::from_utf16_lossy(&name[..end]),
    })
}
