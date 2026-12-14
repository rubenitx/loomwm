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
fn dual_role_remap_taps_or_holds_and_releases_the_target() {
    let mut engine = engine("[input.remap]\ncapslock = { tap = 'escape', hold = 'ctrl' }");
    let ctrl = Target::of(loom_config::RemapKey::LCtrl);
    let escape = Target::of("escape".parse().unwrap());
    assert!(engine.wants_keyboard() && engine.wants_mouse());
    assert!(engine.key(CAPS, true, 0).suppressed);
    assert!(engine.hold_pending());
    assert_eq!(engine.hold_timeout(179), None);
    assert_eq!(engine.key(CAPS, false, 179).pulse, Some(escape));
    assert!(!engine.hold_pending());
    assert!(engine.release_all().is_empty());

    engine.key(CAPS, true, 1000);
    assert_eq!(engine.hold_timeout(1180), Some(ctrl));
    assert_eq!(engine.key(CAPS, false, 1181).replace, Some(ctrl));
    engine.key(CAPS, true, 2000);
    let companion = engine.key(u32::from(b'A'), true, 2001);
    assert_eq!(companion.before, Some(ctrl));
    assert_eq!(companion.replace, None);
    assert!(!companion.suppressed);
    assert_eq!(engine.release_all(), [ctrl]);

    engine.key(CAPS, true, 3000);
    // The mouse path and timer-failure fallback commit before the normal timeout.
    assert_eq!(engine.commit_hold(), Some(ctrl));
    assert!(!engine.hold_pending());
    assert_eq!(engine.hold_timeout(3180), None);
    let release = engine.key(CAPS, false, 3001);
    assert_eq!(release.replace, Some(ctrl));
    assert_eq!(release.pulse, None);
}

#[test]
fn capture_releases_held_remaps_and_suspends_keyboard_effects_through_reload() {
    let source =
        "[input.remap]\ncapslock = 'ctrl'\n[keybindings]\n'double-ctrl' = 'toggle-palette'";
    let mut engine = engine(source);
    let ctrl = Target::of(loom_config::RemapKey::LCtrl);
    assert_eq!(engine.key(CAPS, true, 0).replace, Some(ctrl));
    assert_eq!(engine.set_capture(true), [ctrl]);
    assert!(!engine.wants_keyboard());
    assert!(!engine.tracks_key(CAPS as u8));
    engine.replace(Engine::new(&source.parse().unwrap()));
    assert_eq!(engine.key(CAPS, true, 20), KeyResult::default());
    assert_eq!(tap(&mut engine, LCTRL, 100), None);
    assert_eq!(tap(&mut engine, LCTRL, 200), None);
    assert!(engine.set_capture(false).is_empty());
    assert!(engine.wants_keyboard());
    assert_eq!(engine.key(CAPS, false, 250).replace, None);
    assert_eq!(tap(&mut engine, LCTRL, 300), None);
    assert_eq!(tap(&mut engine, LCTRL, 400), Some(Command::TogglePalette));
}

#[test]
fn mouse_button_config_requests_a_hook() {
    let source = "
        [input.remap]
        capslock = 'ctrl'
        [input.mouse_buttons]
        x1 = { key = 'ctrl+tab' }
        x2 = { command = 'workspace back' }
        middle = { key = 'escape' }
        tilt-left = { command = 'focus left' }
        tilt-right = { command = 'focus right' }
    ";
    let config = source
        .parse::<Config>()
        .expect("valid mouse button configuration");
    let mut engine = Engine::new(&config);
    assert!(engine.wants_mouse());
    use MouseButton::*;
    use MouseResult::*;
    let ctrl_tab = Keys([
        Some(Target::of(RemapKey::LCtrl)),
        None,
        None,
        None,
        Some(Target::of("tab".parse().unwrap())),
    ]);
    assert_eq!(engine.mouse_remap(X1, false), Pass);
    assert_eq!(engine.mouse_remap(X1, true), ctrl_tab);
    assert_eq!(engine.mouse_remap(X1, true), Swallow);
    assert_eq!(engine.mouse_remap(X1, false), Swallow);
    assert_eq!(
        engine.mouse_remap(X2, true),
        Command(loom_core::Command::WorkspaceBack)
    );
    assert_eq!(
        engine.mouse_remap(Middle, true),
        Keys([
            None,
            None,
            None,
            None,
            Some(Target::of("escape".parse().unwrap()))
        ])
    );
    for (button, dir) in [
        (TiltLeft, loom_core::Direction::Left),
        (TiltRight, loom_core::Direction::Right),
    ] {
        for _ in 0..2 {
            assert_eq!(
                engine.mouse_remap(button, true),
                Command(loom_core::Command::Focus(dir))
            );
        }
    }
    engine.set_capture(true);
    assert_eq!(engine.mouse_remap(X2, false), Swallow);
    assert_eq!(engine.mouse_remap(X2, true), Pass);
    engine.set_capture(false);
    engine.replace(Engine::new(&Config::default()));
    assert_eq!(engine.mouse_remap(Middle, false), Swallow);
    assert!(!engine.wants_mouse());
    assert_eq!(engine.mouse_remap(X1, true), Pass);
    for invalid in [
        "left = { key = 'tab' }",
        "x1 = { key = 'ctrl+ctrl+tab' }",
        "x1 = { command = 'exec calc.exe' }",
        "x1 = { key = 'tab', command = 'focus left' }",
    ] {
        assert!(
            format!("[input.mouse_buttons]\n{invalid}")
                .parse::<Config>()
                .is_err()
        );
    }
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
fn reconfiguring_preserves_the_original_target_until_physical_up() {
    let mut engine = engine("[input.remap]\ncapslock = 'ctrl'");
    let ctrl = Target::of(loom_config::RemapKey::LCtrl);
    assert_eq!(engine.key(CAPS, true, 0).replace, Some(ctrl));
    engine.replace(Engine::new(&Config::default()));
    assert!(engine.wants_keyboard());
    assert!(engine.tracks_key(CAPS as u8));
    assert_eq!(engine.key(CAPS, true, 10).replace, Some(ctrl));
    assert_eq!(engine.key(CAPS, false, 20).replace, Some(ctrl));
    assert_eq!(engine.release_all(), []);
    assert!(!engine.wants_keyboard());
    assert_eq!(engine.key(CAPS, true, 30), KeyResult::default());
}

#[test]
fn a_new_remap_does_not_change_a_held_keys_release_target() {
    let source = "[input.remap]\ncapslock = 'lctrl'";
    let ctrl = Target::of(loom_config::RemapKey::LCtrl);
    let win = Target::of(loom_config::RemapKey::LWin);
    let mut input = engine(source);
    assert_eq!(input.key(CAPS, true, 0).replace, Some(ctrl));
    input.replace(engine("[input.remap]\ncapslock = 'lwin'"));
    assert_eq!(input.key(CAPS, false, 1).replace, Some(ctrl));
    assert_eq!(input.key(CAPS, true, 2).replace, Some(win));
    assert_eq!(input.set_capture(true), [win]);
    assert!(input.set_capture(false).is_empty());
    assert_eq!(input.key(CAPS, false, 3).replace, None);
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
