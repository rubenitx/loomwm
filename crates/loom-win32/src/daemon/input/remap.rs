//! Key remap table and the bookkeeping that keeps remapped keys from sticking.

use loom_config::{Remap, RemapKey};

use crate::daemon::decisions::virtual_key;

/// The key to inject in place of a remapped one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::daemon) struct Target {
    pub vk: u8,
    /// Whether the key needs `KEYEVENTF_EXTENDEDKEY` when injected.
    pub extended: bool,
}

impl Target {
    pub fn of(key: RemapKey) -> Self {
        let vk = vk_of(key);
        Self {
            vk,
            extended: matches!(
                vk,
                0x21..=0x28 // page up/down, end, home, arrows
                    | 0x2c // print screen
                    | 0x2d // insert
                    | 0x2e // delete
                    | 0x5b..=0x5d // windows keys and apps
                    | 0x90 // num lock
                    | 0xa3 // right control
                    | 0xa5 // right alt
            ),
        }
    }
}

fn vk_of(key: RemapKey) -> u8 {
    match key {
        // Every configurable key has a virtual-key code below 0xff.
        RemapKey::Key(key) => virtual_key(key) as u8,
        RemapKey::CapsLock => 0x14,
        RemapKey::LShift => 0xa0,
        RemapKey::RShift => 0xa1,
        RemapKey::LCtrl => 0xa2,
        RemapKey::RCtrl => 0xa3,
        RemapKey::LAlt => 0xa4,
        RemapKey::RAlt => 0xa5,
        RemapKey::LWin => 0x5b,
        RemapKey::RWin => 0x5c,
        RemapKey::Apps => 0x5d,
        RemapKey::Insert => 0x2d,
        RemapKey::Delete => 0x2e,
        RemapKey::PrintScreen => 0x2c,
        RemapKey::ScrollLock => 0x91,
        RemapKey::Pause => 0x13,
        RemapKey::NumLock => 0x90,
    }
}

/// Source virtual key to target, precomputed so the hook callback does one array lookup.
#[derive(Debug, Clone)]
pub(in crate::daemon) struct RemapTable {
    targets: Box<[Option<Target>; 256]>,
    len: usize,
}

impl RemapTable {
    pub fn new(remaps: &[Remap]) -> Self {
        let mut targets = Box::new([None; 256]);
        let mut len = 0;
        for remap in remaps {
            let slot = &mut targets[usize::from(vk_of(remap.from))];
            len += usize::from(slot.is_none());
            *slot = Some(Target::of(remap.to));
        }
        Self { targets, len }
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn lookup(&self, vk: u8) -> Option<Target> {
        self.targets[usize::from(vk)]
    }
}

/// Applies a table and remembers which remapped keys are down, so each one is released with
/// the target it was pressed with, and every one can be released at once on shutdown.
#[derive(Debug)]
pub(in crate::daemon) struct Remapper {
    table: RemapTable,
    held: Box<[Option<Target>; 256]>,
}

impl Remapper {
    pub fn new(table: RemapTable) -> Self {
        Self {
            table,
            held: Box::new([None; 256]),
        }
    }

    /// For a physical key event, the injection that replaces it, or `None` to let it through.
    pub fn translate(&mut self, vk: u8, down: bool) -> Option<Target> {
        let held = &mut self.held[usize::from(vk)];
        if down {
            // Autorepeat keeps the target the key went down with.
            let target = held.or_else(|| self.table.lookup(vk))?;
            *held = Some(target);
            Some(target)
        } else {
            // A key that went down before it was remapped must come up unchanged.
            held.take()
        }
    }

    pub fn maps(&self, vk: u8) -> bool {
        self.table.lookup(vk).is_some()
    }

    pub fn is_active(&self) -> bool {
        !self.table.is_empty()
    }

    /// Forget every held key and return the targets to release.
    pub fn release_all(&mut self) -> Vec<Target> {
        self.held.iter_mut().filter_map(Option::take).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_config::Key;

    const CAPS: u8 = 0x14;
    const LCTRL: Target = Target {
        vk: 0xa2,
        extended: false,
    };

    fn capslock_to_ctrl() -> RemapTable {
        RemapTable::new(&[Remap {
            from: RemapKey::CapsLock,
            to: RemapKey::LCtrl,
        }])
    }

    #[test]
    fn builds_a_table_and_looks_keys_up() {
        let table = RemapTable::new(&[
            Remap {
                from: RemapKey::CapsLock,
                to: RemapKey::LCtrl,
            },
            Remap {
                from: RemapKey::Key(Key::Letter('a')),
                to: RemapKey::RAlt,
            },
            Remap {
                from: RemapKey::Insert,
                to: RemapKey::Key(Key::Function(13)),
            },
        ]);
        assert!(!table.is_empty());
        assert_eq!(table.lookup(CAPS), Some(LCTRL));
        assert_eq!(
            table.lookup(b'A'),
            Some(Target {
                vk: 0xa5,
                extended: true
            })
        );
        assert_eq!(
            table.lookup(0x2d),
            Some(Target {
                vk: 0x7c,
                extended: false
            })
        );
        assert_eq!(table.lookup(b'B'), None);
        assert!(RemapTable::new(&[]).is_empty());
    }

    #[test]
    fn extended_keys_are_flagged() {
        for (key, extended) in [
            (RemapKey::RCtrl, true),
            (RemapKey::RAlt, true),
            (RemapKey::LWin, true),
            (RemapKey::Apps, true),
            (RemapKey::Delete, true),
            (RemapKey::Key(Key::Left), true),
            (RemapKey::Key(Key::PageDown), true),
            (RemapKey::LCtrl, false),
            (RemapKey::CapsLock, false),
            (RemapKey::Pause, false),
            (RemapKey::Key(Key::Letter('a')), false),
        ] {
            assert_eq!(Target::of(key).extended, extended, "{key:?}");
        }
    }

    #[test]
    fn a_remapped_key_is_replaced_down_and_up() {
        let mut remapper = Remapper::new(capslock_to_ctrl());
        assert_eq!(remapper.translate(CAPS, true), Some(LCTRL));
        assert_eq!(remapper.translate(CAPS, true), Some(LCTRL), "autorepeat");
        assert_eq!(remapper.translate(CAPS, false), Some(LCTRL));
        assert_eq!(remapper.release_all(), []);
    }

    #[test]
    fn other_keys_pass_through() {
        let mut remapper = Remapper::new(capslock_to_ctrl());
        assert_eq!(remapper.translate(b'A', true), None);
        assert_eq!(remapper.translate(b'A', false), None);
    }

    #[test]
    fn a_key_up_without_a_remapped_down_passes_through() {
        let mut remapper = Remapper::new(capslock_to_ctrl());
        assert_eq!(remapper.translate(CAPS, false), None);
    }

    #[test]
    fn held_keys_are_released_once() {
        let mut remapper = Remapper::new(RemapTable::new(&[
            Remap {
                from: RemapKey::CapsLock,
                to: RemapKey::LCtrl,
            },
            Remap {
                from: RemapKey::Insert,
                to: RemapKey::RWin,
            },
        ]));
        remapper.translate(CAPS, true);
        remapper.translate(0x2d, true);
        remapper.translate(0x2d, false);
        assert_eq!(remapper.release_all(), [LCTRL]);
        assert_eq!(remapper.release_all(), []);
        assert_eq!(
            remapper.translate(CAPS, false),
            None,
            "nothing left to release"
        );
    }
}
