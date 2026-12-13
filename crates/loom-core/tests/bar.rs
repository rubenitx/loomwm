use loom_core::{
    Rect,
    bar::{layout_work_area, top_bar_rect},
};

#[test]
fn appbar_uses_physical_monitor_origin_and_scales_only_height() {
    let left = Rect::new(-1920, -180, 1920, 1080);
    assert_eq!(top_bar_rect(left, 32, 96), Rect::new(-1920, -180, 1920, 32));
    assert_eq!(
        top_bar_rect(left, 32, 144),
        Rect::new(-1920, -180, 1920, 48)
    );
    assert_eq!(
        top_bar_rect(left, 31, 120),
        Rect::new(-1920, -180, 1920, 39)
    );
    assert_eq!(top_bar_rect(left, 0, 96), Rect::new(-1920, -180, 1920, 1));
}

#[test]
fn only_reserves_the_part_of_the_appbar_not_already_in_the_work_area() {
    // A separate shell bar already occupies the first 28 px of this monitor.
    let shell = Rect::new(-1920, -152, 1920, 1052);
    let reserved = Rect::new(-1920, -104, 1920, 1004);
    let expected = Rect::new(-1920, -88, 1920, 988);
    assert_eq!(layout_work_area(shell, 48, None, 16), expected);
    assert_eq!(layout_work_area(reserved, 48, Some(-104), 16), expected);
    // Shell work-area broadcasts and the registered position may arrive in either order.
    assert_eq!(layout_work_area(shell, 48, Some(-104), 16), expected);
    let lower = Rect::new(-1920, -94, 1920, 994);
    assert_eq!(
        layout_work_area(lower, 48, Some(-104), 16),
        Rect::new(-1920, -78, 1920, 978)
    );
}

#[test]
fn layout_reservation_never_produces_a_negative_work_area() {
    let tiny = Rect::new(0, 0, 100, 8);
    assert_eq!(
        layout_work_area(tiny, 48, None, 16),
        Rect::new(0, 8, 100, 0)
    );
}
