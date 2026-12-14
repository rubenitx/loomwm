//! Key remap table and the bookkeeping that keeps remapped keys from sticking.

use loom_config::{DUAL_ROLE_HOLD_MS, Remap, RemapKey};

/// The key to inject in place of a remapped one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::daemon) struct Target {
    pub vk: u8,
    /// Whether the key needs `KEYEVENTF_EXTENDEDKEY` when injected.
    pub extended: bool,
}

impl Target {
    pub fn of(key: RemapKey) -> Self {
        let vk = key.virtual_key();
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

#[derive(Debug, Clone, Copy)]
struct Mapping {
    target: Target,
    tap: Option<Target>,
}

#[derive(Debug, Clone, Copy)]
struct Pending {
    vk: u8,
    at: u32,
    mapping: Mapping,
}

#[derive(Default)]
pub(in crate::daemon) struct Remapped {
    pub before: Option<Target>,
    pub replace: Option<Target>,
    pub pulse: Option<Target>,
    pub suppressed: bool,
}

/// Precomputed routes indexed by the physical virtual key.
#[derive(Debug, Clone)]
pub(in crate::daemon) struct RemapTable {
    targets: Box<[Option<Mapping>; 256]>,
    len: usize,
    dual_role: bool,
}

impl RemapTable {
    pub fn new(remaps: &[Remap]) -> Self {
        let mut targets = Box::new([None; 256]);
        for remap in remaps {
            targets[usize::from(remap.from.virtual_key())] = Some(Mapping {
                target: Target::of(remap.to),
                tap: remap.tap.map(Target::of),
            });
        }
        Self {
            targets,
            len: remaps.len(),
            dual_role: remaps.iter().any(|remap| remap.tap.is_some()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[cfg(test)]
    fn lookup(&self, vk: u8) -> Option<Target> {
        self.mapping(vk).map(|mapping| mapping.target)
    }

    fn mapping(&self, vk: u8) -> Option<Mapping> {
        self.targets[usize::from(vk)]
    }
}

/// Keeps the target each key went down with, so no injected modifier stays held at shutdown.
#[derive(Debug)]
pub(in crate::daemon) struct Remapper {
    table: RemapTable,
    held: Box<[Option<Target>; 256]>,
    pending: Option<Pending>,
}

impl Remapper {
    pub fn new(table: RemapTable) -> Self {
        Self {
            table,
            held: Box::new([None; 256]),
            pending: None,
        }
    }

    /// One undecided source at a time: pressing another key commits its hold first.
    pub fn key(&mut self, vk: u8, down: bool, time: u32) -> Remapped {
        let mut result = Remapped::default();
        if let Some(pending) = self.pending {
            if pending.vk == vk {
                result.suppressed = true;
                if !down {
                    self.pending = None;
                    result.pulse = if time.wrapping_sub(pending.at) < DUAL_ROLE_HOLD_MS {
                        pending.mapping.tap
                    } else {
                        Some(pending.mapping.target)
                    };
                }
                return result;
            }
            if down {
                result.before = self.commit_hold();
            }
        }
        let held = &mut self.held[usize::from(vk)];
        if !down {
            result.replace = held.take();
        } else if let Some(target) = *held {
            result.replace = Some(target);
        } else if let Some(mapping) = self.table.mapping(vk) {
            if mapping.tap.is_some() {
                self.pending = Some(Pending {
                    vk,
                    at: time,
                    mapping,
                });
                result.suppressed = true;
            } else {
                *held = Some(mapping.target);
                result.replace = Some(mapping.target);
            }
        }
        result
    }

    #[cfg(test)]
    fn translate(&mut self, vk: u8, down: bool) -> Option<Target> {
        self.key(vk, down, 0).replace
    }

    pub fn commit_hold(&mut self) -> Option<Target> {
        let pending = self.pending.take()?;
        let target = pending.mapping.target;
        self.held[usize::from(pending.vk)] = Some(target);
        Some(target)
    }

    pub fn timeout(&mut self, now: u32) -> Option<Target> {
        if self
            .pending
            .is_some_and(|p| now.wrapping_sub(p.at) >= DUAL_ROLE_HOLD_MS)
        {
            self.commit_hold()
        } else {
            None
        }
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn has_dual_role(&self) -> bool {
        self.table.dual_role || self.pending.is_some()
    }

    pub fn is_active(&self) -> bool {
        !self.table.is_empty()
    }

    pub fn keep_routes_from(&mut self, previous: &mut Self) {
        std::mem::swap(&mut self.held, &mut previous.held);
        std::mem::swap(&mut self.pending, &mut previous.pending);
    }

    pub fn routes(&self, vk: u8) -> bool {
        self.is_replaced(vk) || self.table.mapping(vk).is_some()
    }

    pub fn is_replaced(&self, vk: u8) -> bool {
        self.held[usize::from(vk)].is_some() || self.pending.is_some_and(|p| p.vk == vk)
    }

    pub fn has_replaced_keys(&self) -> bool {
        self.pending.is_some() || self.held.iter().any(Option::is_some)
    }

    pub fn release_all(&mut self) -> Vec<Target> {
        self.pending = None;
        self.held.iter_mut().filter_map(Option::take).collect()
    }
}

/// Tracks successful synthetic downs separately from physical remap routes. A panic or
/// a failed SendInput up can leave a synthetic key held after its physical route is gone.
#[cfg(any(windows, test))]
pub(in crate::daemon) struct InjectedKeys([Option<Target>; 256]);

#[cfg(any(windows, test))]
impl InjectedKeys {
    pub const fn new() -> Self {
        Self([None; 256])
    }

    pub fn sent(&mut self, target: Target, down: bool) {
        self.0[usize::from(target.vk)] = down.then_some(target);
    }

    pub fn held(&self) -> impl Iterator<Item = Target> + '_ {
        self.0.iter().copied().flatten()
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
            tap: None,
        }])
    }

    #[test]
    fn builds_a_table_and_looks_keys_up() {
        let table = RemapTable::new(&[
            Remap {
                from: RemapKey::CapsLock,
                to: RemapKey::LCtrl,
                tap: None,
            },
            Remap {
                from: RemapKey::Key(Key::Letter('a')),
                to: RemapKey::RAlt,
                tap: None,
            },
            Remap {
                from: RemapKey::Insert,
                to: RemapKey::Key(Key::Function(13)),
                tap: None,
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
    fn injected_downs_are_tracked_once_until_a_matching_up_is_sent() {
        let mut injected = InjectedKeys::new();
        let rwin = Target::of(RemapKey::RWin);
        injected.sent(LCTRL, true);
        injected.sent(LCTRL, true);
        injected.sent(rwin, true);
        assert_eq!(injected.held().collect::<Vec<_>>(), [rwin, LCTRL]);
        injected.sent(LCTRL, false);
        assert_eq!(injected.held().collect::<Vec<_>>(), [rwin]);
        injected.sent(rwin, false);
        assert_eq!(injected.held().next(), None);
    }

    #[test]
    fn held_keys_are_released_once() {
        let mut remapper = Remapper::new(RemapTable::new(&[
            Remap {
                from: RemapKey::CapsLock,
                to: RemapKey::LCtrl,
                tap: None,
            },
            Remap {
                from: RemapKey::Insert,
                to: RemapKey::RWin,
                tap: None,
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
