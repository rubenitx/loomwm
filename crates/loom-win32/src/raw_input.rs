//! Device inventory for the local Input MCP tool.

use std::{collections::BTreeMap, fmt::Write as _};

use serde::Serialize;

#[cfg(windows)]
mod platform;
#[cfg(windows)]
pub use platform::list;

#[derive(Serialize)]
pub struct InputDevice {
    id: String,
    kind: &'static str,
    kinds: Vec<&'static str>,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    vid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vendor: Option<&'static str>,
    internal: bool,
}

#[derive(Default)]
struct Metadata {
    container: Option<u128>,
    internal: bool,
    product: Option<String>,
    bus_description: Option<String>,
    description: Option<String>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum PhysicalDevice {
    Container(u128),
    Path(String),
}

#[derive(Clone, Copy)]
struct DeviceIds {
    vid: u16,
    pid: u16,
    usb_vendor: bool,
}

// The system container can include unrelated built-in devices.
const SYSTEM_CONTAINER: u128 = 0x00000000_0000_0000_ffff_ffffffffffff;

fn inventory(
    entries: impl IntoIterator<Item = (&'static str, String)>,
    lookup: impl Fn(&str) -> Metadata,
) -> Vec<InputDevice> {
    let mut groups = BTreeMap::new();
    for (kind, id) in entries {
        let path = id.to_ascii_uppercase();
        let data = lookup(&id);
        let key = match data.container {
            Some(id) if id != 0 && id != SYSTEM_CONTAINER => PhysicalDevice::Container(id),
            _ => PhysicalDevice::Path(collection_key(&path)),
        };
        let product = device_ids(&path);
        let internal = data.internal || path.starts_with(r"\\?\ACPI#");
        let label = [data.product, data.bus_description, data.description]
            .into_iter()
            .enumerate()
            .filter_map(|(rank, name)| Some((rank, name?.trim().to_owned())))
            .find(|(_, name)| !name.is_empty());
        groups
            .entry(key)
            .or_insert_with(Vec::new)
            .push((id, kind, product, internal, label));
    }

    groups
        .into_values()
        .map(|mut group| {
            group.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            let (id, _, _, _, _) = &group[0];
            let mut kinds: Vec<_> = group.iter().map(|entry| entry.1).collect();
            kinds.sort_unstable();
            kinds.dedup();
            // Report the touchpad rather than its mouse compatibility collection.
            let kind = if kinds.contains(&"touchpad") {
                "touchpad"
            } else {
                kinds[0]
            };
            let ids = group.iter().find_map(|entry| entry.2);
            let vendor = ids
                .filter(|ids| ids.usb_vendor)
                .and_then(|ids| vendor_name(ids.vid));
            let internal = group.iter().any(|entry| entry.3);
            let name = group
                .iter()
                .filter_map(|entry| entry.4.as_ref())
                .min_by_key(|(rank, _)| rank)
                .map_or_else(
                    || generic_name(kind, internal, vendor, ids),
                    |(_, name)| name.clone(),
                );
            InputDevice {
                id: id.clone(),
                kind,
                kinds,
                name,
                vid: ids.map(|ids| format!("{:04X}", ids.vid)),
                pid: ids.map(|ids| format!("{:04X}", ids.pid)),
                vendor,
                internal,
            }
        })
        .collect()
}

fn generic_name(
    kind: &str,
    internal: bool,
    vendor: Option<&str>,
    ids: Option<DeviceIds>,
) -> String {
    let mut name = if let Some(vendor) = vendor {
        format!("{vendor} {kind}")
    } else if internal {
        format!("Built-in {kind}")
    } else {
        let mut name = kind.to_owned();
        name[..1].make_ascii_uppercase();
        name
    };
    if let Some(DeviceIds { vid, pid, .. }) = ids {
        let _ = write!(name, " ({vid:04X}:{pid:04X})");
    }
    name
}

fn device_ids(path: &str) -> Option<DeviceIds> {
    let hardware = path.strip_prefix(r"\\?\HID#")?.split('#').next()?;
    if let Some(usb) = hardware.strip_prefix("VID_") {
        let (vid, rest) = usb.split_once("&PID_")?;
        Some(DeviceIds {
            vid: hex_id(vid)?,
            pid: hex_id(rest.split('&').next()?)?,
            usb_vendor: true,
        })
    } else {
        // Bluetooth LE encodes the two-digit PnP vendor-id source before the VID.
        let (_, ble) = hardware.split_once("_DEV_VID&")?;
        let (vid, rest) = ble.split_once("_PID&")?;
        if vid.len() != 6 {
            return None;
        }
        let source = vid.get(..2)?;
        if !matches!(source, "01" | "02") {
            return None;
        }
        let vid = hex_id(vid.get(2..)?)?;
        // Source 01 uses Bluetooth SIG company IDs, not the USB vendor table.
        Some(DeviceIds {
            vid,
            pid: hex_id(rest.split('_').next()?)?,
            usb_vendor: source == "02",
        })
    }
}

fn hex_id(id: &str) -> Option<u16> {
    (id.len() == 4 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u16::from_str_radix(id, 16).ok())
        .flatten()
}

fn vendor_name(vid: u16) -> Option<&'static str> {
    Some(match vid {
        0x03f0 => "HP",
        0x045e => "Microsoft",
        0x046d => "Logitech",
        0x04f3 => "ELAN",
        0x05ac => "Apple",
        0x06cb => "Synaptics",
        0x1532 => "Razer",
        0x17ef => "Lenovo",
        0x1b1c => "Corsair",
        0x413c => "Dell",
        _ => return None,
    })
}

fn collection_key(path: &str) -> String {
    if let Some((hardware, rest)) = path
        .strip_prefix(r"\\?\HID#")
        .and_then(|path| path.split_once('#'))
        && let Some((hardware, collection)) = hardware.rsplit_once("&COL")
        && collection.len() == 2
        && collection.bytes().all(|b| b.is_ascii_hexdigit())
        && let Some((instance, _)) = rest.split_once("#{")
        && let Some((instance, index)) = instance.rsplit_once('&')
        && hex_id(index).is_some()
    {
        // Keep the HID interface and its instance, dropping only the collection indices.
        format!(r"\\?\HID#{hardware}#{instance}")
    } else {
        path.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::{Metadata, inventory};
    use serde_json::json;

    const BLE: &str = r"\\?\HID#{00001812-0000-1000-8000-00805f9b34fb}_Dev_VID&02046d_PID&b034_REV&0009_0123456789ab#8&75d3&0&0000#{378de44c-56ef-11d1-bc8c-00a0c91405dd}";
    const USB: &str = r"\\?\HID#VID_9D5B&PID_240B&MI_02&Col04#8&abc&0&0003#{378de44c-56ef-11d1-bc8c-00a0c91405dd}";
    const ACPI: &str = r"\\?\ACPI#LEN030B#4&123&0#{884b96c3-56ef-11d1-bc8c-00a0c91405dd}";

    #[test]
    fn parses_ble_vendor_and_preserves_raw_id() {
        let devices = inventory([("mouse", BLE.into())], |_| Metadata::default());
        assert_eq!(
            serde_json::to_value(&devices[0]).unwrap(),
            json!({
                "id":BLE,"kind":"mouse","kinds":["mouse"],"name":"Logitech mouse (046D:B034)",
                "vid":"046D","pid":"B034","vendor":"Logitech","internal":false
            })
        );
    }

    #[test]
    fn parses_usb_ids_and_deduplicates_collections_not_identical_models() {
        let col_one = USB.replace("Col04", "Col01").replace("&0003#", "&0000#");
        let other_unit = USB.replace("8&abc", "8&def");
        let devices = inventory(
            [
                ("mouse", USB.into()),
                ("keyboard", col_one),
                ("mouse", other_unit),
            ],
            |_| Metadata::default(),
        );
        let devices = serde_json::to_value(devices).unwrap();
        assert_eq!(devices.as_array().unwrap().len(), 2);
        assert_eq!(devices[0]["vid"], "9D5B");
        assert_eq!(devices[0]["pid"], "240B");
        assert_eq!(devices[0]["name"], "Keyboard (9D5B:240B)");
        assert_eq!(devices[0]["kinds"], json!(["keyboard", "mouse"]));
    }

    #[test]
    fn prefers_hid_product_then_bus_then_device_description() {
        let devices = inventory(
            [
                ("mouse", BLE.into()),
                ("mouse", USB.into()),
                ("keyboard", ACPI.into()),
            ],
            |id| Metadata {
                product: (id == BLE).then(|| " MX Master 3S ".into()),
                bus_description: (id != ACPI).then(|| "Bus-reported model".into()),
                description: Some("Device description".into()),
                ..Default::default()
            },
        );
        let name = |id| &devices.iter().find(|entry| entry.id == id).unwrap().name;
        assert_eq!(name(BLE), "MX Master 3S");
        assert_eq!(name(USB), "Bus-reported model");
        assert_eq!(name(ACPI), "Device description");
    }

    #[test]
    fn groups_interfaces_by_container_but_not_system_devices() {
        let touchpad_mouse = USB.replace("MI_02", "MI_01");
        let another_keyboard = ACPI.replace("LEN030B", "PNP0303");
        let devices = inventory(
            [
                ("mouse", touchpad_mouse.clone()),
                ("touchpad", USB.into()),
                ("keyboard", ACPI.into()),
                ("keyboard", another_keyboard),
            ],
            |id| {
                if id == USB || id == touchpad_mouse {
                    Metadata {
                        container: Some(42),
                        internal: true,
                        ..Default::default()
                    }
                } else {
                    Metadata {
                        container: Some(super::SYSTEM_CONTAINER),
                        ..Default::default()
                    }
                }
            },
        );
        assert_eq!(devices.len(), 3);
        assert_eq!(devices[0].kind, "touchpad");
        assert_eq!(devices[0].kinds, ["mouse", "touchpad"]);
        assert!(devices.iter().all(|entry| entry.internal));
    }

    #[test]
    fn marks_acpi_keyboard_internal_without_inventing_a_model() {
        let devices = inventory([("keyboard", ACPI.into())], |_| Metadata::default());
        assert_eq!(
            serde_json::to_value(&devices[0]).unwrap(),
            json!({
                "id":ACPI,"kind":"keyboard","kinds":["keyboard"],"name":"Built-in keyboard",
                "internal":true
            })
        );
    }
}
