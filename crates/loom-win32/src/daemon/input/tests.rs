use super::*;

const CAPS: u32 = 0x14;
const LCTRL: u32 = 0xa2;

fn engine(config: &str) -> Engine {
    Engine::new(&config.parse().unwrap())
}

fn tap(engine: &mut Engine, vk: u32, at: u32) -> Option<Command> {
    engine.key(vk, true, at);
    engine.key(vk, false, at + 20).trigger
}

#[test]
fn a_default_config_installs_nothing() {
    let engine = Engine::new(&Config::default());
    assert!(!engine.wants_keyboard());
    assert!(!engine.wants_mouse());
}

#[test]
fn double_tap_bindings_dispatch_their_command() {
    let mut engine = engine(
        "[keybindings]\n\"double-ctrl\" = \"toggle-palette\"\n\"double-alt\" = \"toggle-overview\"",
    );
    assert!(engine.wants_keyboard() && engine.wants_mouse());
    assert_eq!(tap(&mut engine, LCTRL, 0), None);
    assert_eq!(
        tap(&mut engine, 0xa3, 100),
        Some(Command::TogglePalette),
        "the right key is the same modifier"
    );
    assert_eq!(tap(&mut engine, 0xa4, 1000), None);
    assert_eq!(tap(&mut engine, 0xa4, 1100), Some(Command::ToggleOverview));
}

#[test]
fn an_unbound_modifier_double_tap_does_nothing() {
    let mut engine = engine("[keybindings]\n\"double-ctrl\" = \"toggle-palette\"");
    tap(&mut engine, 0xa0, 0);
    assert_eq!(tap(&mut engine, 0xa0, 100), None);
}

#[test]
fn the_window_comes_from_the_config() {
    let mut engine =
        engine("[input]\ndouble_tap_ms = 100\n[keybindings]\n\"double-ctrl\" = \"toggle-palette\"");
    tap(&mut engine, LCTRL, 0);
    assert_eq!(tap(&mut engine, LCTRL, 150), None);
    assert_eq!(tap(&mut engine, LCTRL, 250), Some(Command::TogglePalette));
}

#[test]
fn ctrl_c_never_fires() {
    let mut engine = engine("[keybindings]\n\"double-ctrl\" = \"toggle-palette\"");
    for at in [0, 100] {
        engine.key(LCTRL, true, at);
        engine.key(u32::from(b'C'), true, at + 5);
        engine.key(u32::from(b'C'), false, at + 10);
        assert_eq!(engine.key(LCTRL, false, at + 15).trigger, None);
    }
}

#[test]
fn mouse_buttons_and_wheel_interrupt_a_double_tap() {
    let mut engine = engine("[keybindings]\n\"double-ctrl\" = \"toggle-palette\"");
    assert!(engine.tracks_key(LCTRL as u8));
    assert!(!engine.tracks_key(b'A'));
    assert!(!engine.tap_pending());
    tap(&mut engine, LCTRL, 0);
    assert!(engine.tap_pending());
    engine.mouse_button(50);
    assert!(!engine.tap_pending());
    assert_eq!(tap(&mut engine, LCTRL, 100), None);
    tap(&mut engine, LCTRL, 1000);
    assert_eq!(engine.wheel(Axis::Vertical, 120 << 16, 1050), None);
    assert_eq!(tap(&mut engine, LCTRL, 1100), None);
}

#[test]
fn a_remapped_key_counts_as_its_target_for_double_taps() {
    let mut engine = engine(
        "[keybindings]\n\"double-ctrl\" = \"toggle-palette\"\n[input.remap]\n\"capslock\" = \"ctrl\"",
    );
    let first = engine.key(CAPS, true, 0);
    assert_eq!(first.replace.map(|t| t.vk), Some(0xa2));
    engine.key(CAPS, false, 20);
    engine.key(CAPS, true, 100);
    let second = engine.key(CAPS, false, 120);
    assert_eq!(second.trigger, Some(Command::TogglePalette));
    assert_eq!(second.replace.map(|t| t.vk), Some(0xa2));
}

#[test]
fn remaps_replace_keys_and_track_what_is_held() {
    let mut engine = engine("[input.remap]\n\"capslock\" = \"ctrl\"");
    assert!(engine.wants_keyboard());
    assert!(!engine.wants_mouse());
    assert!(engine.tracks_key(CAPS as u8));
    assert!(!engine.tracks_key(b'A'));
    assert!(!engine.tracks_key(LCTRL as u8));
    assert_eq!(engine.key(u32::from(b'A'), true, 0), KeyResult::default());
    let down = engine.key(CAPS, true, 1);
    assert_eq!(down.replace.map(|t| t.vk), Some(0xa2));
    assert_eq!(engine.release_all().len(), 1);
    assert_eq!(engine.release_all(), []);
}

#[test]
fn keys_outside_the_virtual_key_range_pass_through() {
    let mut engine = engine("[input.remap]\n\"capslock\" = \"ctrl\"");
    assert_eq!(engine.key(0x1ff, true, 0), KeyResult::default());
}

#[test]
fn reconfiguring_releases_held_keys_before_the_new_tables_apply() {
    let mut engine = engine("[input.remap]\n\"capslock\" = \"ctrl\"");
    engine.key(CAPS, true, 0);
    let released = engine.replace(Engine::new(&Config::default()));
    assert_eq!(released.iter().map(|t| t.vk).collect::<Vec<_>>(), [0xa2]);
    assert!(!engine.wants_keyboard());
    assert_eq!(engine.key(CAPS, true, 10), KeyResult::default());
}

#[test]
fn wheel_inversion_follows_the_config() {
    let mut engine = engine("[input]\ninvert_wheel = true");
    assert!(engine.wants_mouse());
    assert!(!engine.wants_keyboard());
    assert!(engine.inverts(Axis::Vertical));
    assert!(!engine.inverts(Axis::Horizontal));
    assert_eq!(engine.wheel(Axis::Vertical, 120 << 16, 0), Some(-120));
    assert_eq!(engine.wheel(Axis::Horizontal, 120 << 16, 0), None);
    let mut both = self::engine("[input]\ninvert_horizontal_wheel = true");
    assert_eq!(both.wheel(Axis::Horizontal, 0xff88 << 16, 0), Some(120));
}
