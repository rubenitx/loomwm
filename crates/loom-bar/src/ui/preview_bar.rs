use loom_config::BarConfig;

pub(crate) struct RowMetrics {
    pub height: f32,
    pub font: f32,
    pub icon: f32,
    pub weights: [f32; 3],
}

impl RowMetrics {
    pub fn new(bar: &BarConfig) -> Self {
        let height = bar.height as f32 * 0.68;
        let available = (height - 10.0).max(1.0);
        let modules = bar.modules();
        let weights = loom_config::BarZone::ALL.map(|zone| {
            let logo = f32::from(zone == loom_config::BarZone::Left);
            let modules: f32 = modules
                .zone(zone)
                .iter()
                .map(|module| match module {
                    loom_config::BarModule::Workspaces => 4.0,
                    loom_config::BarModule::FocusedTitle => 2.0,
                    _ => 1.0,
                })
                .sum();
            logo + modules
        });
        Self {
            height,
            font: (bar.font_size as f32 * 0.73).min(available),
            icon: (bar.icon_size as f32 * 0.75).min(available),
            weights,
        }
    }
}

#[test]
fn dense_default_readouts_keep_a_share_of_the_row_even_with_workspaces() {
    let bar = BarConfig::default();
    let row = RowMetrics::new(&bar);
    assert_eq!(row.weights, [3.0, 4.0, 5.0]);
    assert_eq!(row.height, bar.height as f32 * 0.68);
    assert!(row.icon + 10.0 <= row.height);
    assert!(row.font + 10.0 <= row.height);
}
