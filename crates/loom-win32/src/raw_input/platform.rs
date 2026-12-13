use std::{io, mem::size_of};

use windows::{
    Win32::{
        Devices::{
            DeviceAndDriverInstallation::{
                CM_Get_DevNode_PropertyW, CM_Get_Device_Interface_PropertyW, CM_Get_Parent,
                CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CONFIGRET, CR_SUCCESS,
            },
            HumanInterfaceDevice::HidD_GetProductString,
            Properties::{
                DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_ContainerId,
                DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_EnumeratorName,
                DEVPKEY_Device_InstanceId, DEVPROP_TYPE_GUID, DEVPROP_TYPE_STRING, DEVPROPTYPE,
            },
        },
        Foundation::{CloseHandle, DEVPROPKEY},
        Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        },
        UI::Input::{
            GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUTDEVICELIST, RID_DEVICE_INFO,
            RIDI_DEVICEINFO, RIDI_DEVICENAME, RIM_TYPEHID, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE,
        },
    },
    core::{GUID, PCWSTR},
};

use super::{InputDevice, Metadata, inventory};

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
        return Ok(inventory(
            devices.iter().take(found as usize).filter_map(device_name),
            metadata,
        ));
    }
    Err(io::Error::other(
        "the Raw Input device list changed while reading it; retry",
    ))
}

fn device_name(device: &RAWINPUTDEVICELIST) -> Option<(&'static str, String)> {
    let kind = if device.dwType == RIM_TYPEKEYBOARD {
        "keyboard"
    } else if device.dwType == RIM_TYPEMOUSE {
        "mouse"
    } else if device.dwType == RIM_TYPEHID && is_touchpad(device) {
        "touchpad"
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
    Some((kind, utf16_name(&name)?))
}

fn is_touchpad(device: &RAWINPUTDEVICELIST) -> bool {
    let mut size = size_of::<RID_DEVICE_INFO>() as u32;
    let mut info = RID_DEVICE_INFO {
        cbSize: size,
        ..Default::default()
    };
    // SAFETY: RIDI_DEVICEINFO fills a live RID_DEVICE_INFO of the declared size.
    let result = unsafe {
        GetRawInputDeviceInfoW(
            Some(device.hDevice),
            RIDI_DEVICEINFO,
            Some((&mut info as *mut RID_DEVICE_INFO).cast()),
            &mut size,
        )
    };
    if result == u32::MAX || info.dwType != RIM_TYPEHID {
        return false;
    }
    // SAFETY: Raw Input tagged this union as HID.
    let hid = unsafe { info.Anonymous.hid };
    (hid.usUsagePage, hid.usUsage) == (0x0d, 0x05) // Digitizers / Touch Pad
}

fn metadata(id: &str) -> Metadata {
    let path: Vec<u16> = id.encode_utf16().chain([0]).collect();
    let path = PCWSTR(path.as_ptr());
    let product = id
        .get(..8)
        .filter(|prefix| prefix.eq_ignore_ascii_case(r"\\?\HID#"))
        .and_then(|_| hid_product(path));
    let mut data = Metadata {
        product,
        ..Default::default()
    };
    let Some(node) = devnode(path) else {
        return data;
    };
    data.container = container_id(node);
    data.description = node_string(node, &DEVPKEY_Device_DeviceDesc);

    let mut node = node;
    for _ in 0..8 {
        if data.bus_description.is_none() {
            data.bus_description = node_string(node, &DEVPKEY_Device_BusReportedDeviceDesc);
        }
        // Do not walk past the HID transport into a hub/controller's ACPI ancestry.
        match node_string(node, &DEVPKEY_Device_EnumeratorName).as_deref() {
            Some(bus) if bus.eq_ignore_ascii_case("ACPI") => {
                data.internal = true;
                break;
            }
            Some(bus) if bus.eq_ignore_ascii_case("HID") => {}
            _ => break,
        }
        let mut parent = 0;
        // SAFETY: parent is writable; Config Manager validates the device node handle.
        if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS {
            break;
        }
        node = parent;
    }
    data
}

fn hid_product(path: PCWSTR) -> Option<String> {
    let mut name = [0_u16; 128];
    // SAFETY: the UTF-16 path is NUL-terminated and the handle is closed exactly once.
    unsafe {
        let handle = CreateFileW(
            path,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
        .ok()?;
        let ok = HidD_GetProductString(
            handle,
            name.as_mut_ptr().cast(),
            size_of::<[u16; 128]>() as u32,
        );
        let _ = CloseHandle(handle);
        ok.then(|| utf16_name(&name)).flatten()
    }
}

fn devnode(path: PCWSTR) -> Option<u32> {
    let instance = string_property(|kind, buffer, size| {
        // SAFETY: path is NUL-terminated; string_property provides a live output buffer.
        unsafe {
            CM_Get_Device_Interface_PropertyW(
                path,
                &DEVPKEY_Device_InstanceId,
                kind,
                Some(buffer),
                size,
                0,
            )
        }
    })?;
    let id: Vec<u16> = instance.encode_utf16().chain([0]).collect();
    let mut node = 0;
    // SAFETY: the UTF-16 instance ID is NUL-terminated; node is writable.
    (unsafe { CM_Locate_DevNodeW(&mut node, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) }
        == CR_SUCCESS)
        .then_some(node)
}

fn node_string(node: u32, key: &DEVPROPKEY) -> Option<String> {
    string_property(|kind, buffer, size| {
        // SAFETY: string_property provides a live output buffer; key is a valid property key.
        unsafe { CM_Get_DevNode_PropertyW(node, key, kind, Some(buffer), size, 0) }
    })
}

fn string_property(
    read: impl FnOnce(&mut DEVPROPTYPE, *mut u8, &mut u32) -> CONFIGRET,
) -> Option<String> {
    let mut buffer = [0_u16; 512];
    let mut size = size_of::<[u16; 512]>() as u32;
    let mut kind = DEVPROPTYPE::default();
    (read(&mut kind, buffer.as_mut_ptr().cast(), &mut size) == CR_SUCCESS
        && kind == DEVPROP_TYPE_STRING)
        .then(|| utf16_name(&buffer))
        .flatten()
}

fn container_id(node: u32) -> Option<u128> {
    let mut id = GUID::zeroed();
    let mut size = size_of::<GUID>() as u32;
    let mut kind = DEVPROPTYPE::default();
    // SAFETY: id is a writable, aligned GUID buffer of the supplied byte size.
    let result = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_ContainerId,
            &mut kind,
            Some((&mut id as *mut GUID).cast()),
            &mut size,
            0,
        )
    };
    (result == CR_SUCCESS && kind == DEVPROP_TYPE_GUID && size as usize == size_of::<GUID>())
        .then_some(id.to_u128())
}

fn utf16_name(units: &[u16]) -> Option<String> {
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    (end > 0).then(|| String::from_utf16_lossy(&units[..end]))
}
