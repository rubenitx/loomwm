use std::collections::{HashMap, HashSet, hash_map::Entry};

use gpui::{Bounds, Pixels};
use loom_core::{Rect, WindowId};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Dwm::{
        DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_VISIBLE,
        DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
        DwmUpdateThumbnailProperties,
    },
};

use crate::overview::{clip_thumbnail, thumbnail_destination};

struct Thumbnail {
    handle: isize,
    geometry: Option<(Rect, Rect)>,
}

impl Thumbnail {
    fn register(destination: HWND, id: WindowId) -> Option<Self> {
        let source = HWND(id.0 as usize as _);
        // SAFETY: The destination is our top-level HWND. Source HWNDs are opaque
        // values from the daemon snapshot; DWM validates them, including stale IDs.
        let handle = unsafe { DwmRegisterThumbnail(destination, source) }.ok()?;
        Some(Self {
            handle,
            geometry: None,
        })
    }

    fn show(&mut self, bounds: [f32; 4], scale: f32, clip: Rect) -> Option<()> {
        // SAFETY: This instance owns a successful DWM registration.
        let size = unsafe { DwmQueryThumbnailSourceSize(self.handle) }.ok()?;
        let size = (size.cx, size.cy);
        let destination = thumbnail_destination(bounds, scale, size)?;
        let geometry = clip_thumbnail(destination, clip, size)?;
        if self.geometry != Some(geometry) {
            let properties = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE,
                rcDestination: to_native(geometry.0),
                rcSource: to_native(geometry.1),
                fVisible: true.into(),
                ..Default::default()
            };
            // SAFETY: The owned registration and initialized properties remain valid for the call.
            unsafe { DwmUpdateThumbnailProperties(self.handle, &properties) }.ok()?;
            self.geometry = Some(geometry);
        }
        Some(())
    }
}

impl Drop for Thumbnail {
    fn drop(&mut self) {
        // SAFETY: This is the unique owner of the handle, even if DWM has already invalidated it.
        let _ = unsafe { DwmUnregisterThumbnail(self.handle) };
    }
}

fn to_native(rect: Rect) -> RECT {
    RECT {
        left: rect.x,
        top: rect.y,
        right: rect.right(),
        bottom: rect.bottom(),
    }
}

#[derive(Default)]
pub(super) struct Thumbnails(HashMap<WindowId, Thumbnail>);

impl Thumbnails {
    pub fn contains(&self, id: WindowId) -> bool {
        self.0.contains_key(&id)
    }

    pub fn sync(
        &mut self,
        hwnd: HWND,
        viewport: Bounds<Pixels>,
        scale: f32,
        slots: &[(WindowId, Rect)],
    ) -> bool {
        let x = f32::from(viewport.origin.x);
        let y = f32::from(viewport.origin.y);
        let physical = |value: f32| (value * scale).round() as i32;
        let clip = Rect::new(
            physical(x),
            physical(y),
            physical(x + f32::from(viewport.size.width)) - physical(x),
            physical(y + f32::from(viewport.size.height)) - physical(y),
        );
        let mut visible = HashSet::new();
        let mut changed = false;
        for &(id, slot) in slots {
            let already_visible = self.contains(id);
            let entry = match self.0.entry(id) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let Some(thumb) = Thumbnail::register(hwnd, id) else {
                        continue;
                    };
                    entry.insert(thumb)
                }
            };
            let bounds = [
                x + slot.x as f32,
                y + slot.y as f32,
                slot.w as f32,
                slot.h as f32,
            ];
            if entry.show(bounds, scale, clip).is_some() {
                visible.insert(id);
                changed |= !already_visible;
            }
        }
        self.0.retain(|id, thumbnail| {
            if visible.contains(id) {
                return true;
            }
            // Failed registrations may have been inserted but never rendered.
            changed |= thumbnail.geometry.is_some();
            false
        });
        changed
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}
