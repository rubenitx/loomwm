use std::collections::HashMap;

use loom_config::Binding;
use loom_core::Command;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey,
};

use super::super::decisions::virtual_hotkey;

#[derive(Default)]
pub(super) struct Hotkeys {
    registered: HashMap<i32, Command>,
    next_id: i32,
}

impl Hotkeys {
    pub fn replace(&mut self, bindings: &[Binding], capturing: bool) {
        self.clear();
        for binding in bindings {
            // Quit is a safety shortcut even during welcome practice or rebinding.
            if capturing && binding.command != Command::Quit {
                continue;
            }
            if self.next_id >= 0xbfff {
                self.next_id = 0;
            }
            self.next_id += 1;
            let id = self.next_id;
            let (mods, vk) = virtual_hotkey(binding.hotkey);
            // SAFETY: the WM thread owns these IDs and has an initialized message queue.
            match unsafe { RegisterHotKey(None, id, HOT_KEY_MODIFIERS(mods), vk) } {
                Ok(()) => {
                    self.registered.insert(id, binding.command.clone());
                }
                Err(error) => log::warn!("could not register binding {:?}: {error}", binding.name),
            }
        }
    }

    pub fn command(&self, id: i32) -> Option<Command> {
        self.registered.get(&id).cloned()
    }

    fn clear(&mut self) {
        for (id, _) in self.registered.drain() {
            // SAFETY: IDs were registered by this same thread.
            let _ = unsafe { UnregisterHotKey(None, id) };
        }
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.clear();
    }
}
