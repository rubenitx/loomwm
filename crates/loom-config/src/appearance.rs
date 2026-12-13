use std::collections::HashSet;

use serde::Deserialize;

use crate::{BarConfig, Error};

macro_rules! choices {
    ($type:ident { $($variant:ident => $key:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
        pub enum $type { $(#[serde(rename = $key)] $variant),+ }

        impl $type {
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $key),+ }
            }
        }
    };
}

choices!(BarModule {
    FocusedTitle => "focused-title", Workspaces => "workspaces", Cpu => "cpu",
    Ram => "ram", Battery => "battery", Clock => "clock", Date => "date",
});
choices!(WorkspaceLabel { Number => "number", Name => "name", Both => "both" });
choices!(ClockFormat { Locale => "locale", Hour24 => "24h", Hour12 => "12h" });
choices!(DateFormat { Short => "short", Long => "long", Iso => "iso" });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarZone {
    Left,
    Center,
    Right,
}

impl BarZone {
    pub const ALL: [Self; 3] = [Self::Left, Self::Center, Self::Right];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarModules(pub [Vec<BarModule>; 3]);

impl BarModules {
    pub fn zone(&self, zone: BarZone) -> &[BarModule] {
        &self.0[zone as usize]
    }

    /// Place one module at the given index in its destination zone, or turn it off.
    pub fn place(&mut self, module: BarModule, destination: Option<(BarZone, usize)>) {
        for zone in &mut self.0 {
            zone.retain(|&item| item != module);
        }
        if let Some((zone, index)) = destination {
            let modules = &mut self.0[zone as usize];
            modules.insert(index.min(modules.len()), module);
        }
    }

    pub fn contains(&self, module: BarModule) -> bool {
        self.0.iter().any(|zone| zone.contains(&module))
    }
}

impl BarConfig {
    pub fn modules(&self) -> BarModules {
        use BarModule::*;
        let right = [
            (Cpu, self.show_stats),
            (Ram, self.show_stats),
            (Battery, self.show_stats),
            (Clock, self.show_clock),
            (Date, self.show_clock),
        ];
        BarModules([
            self.left.clone().unwrap_or_else(|| {
                if self.show_focused_title {
                    vec![FocusedTitle]
                } else {
                    vec![]
                }
            }),
            self.center.clone().unwrap_or_else(|| vec![Workspaces]),
            self.right.clone().unwrap_or_else(|| {
                right
                    .into_iter()
                    .filter_map(|(module, on)| on.then_some(module))
                    .collect()
            }),
        ])
    }

    pub fn monitor_enabled(&self, index: usize) -> bool {
        self.enabled && !self.hidden_monitors.contains(&index)
    }

    pub(crate) fn validate(&self) -> Result<(), Error> {
        range("bar.height", self.height, 16, 96)?;
        range("bar.radius", self.radius, 0, 32)?;
        range("bar.background_opacity", self.background_opacity, 0.0, 1.0)?;
        range("bar.font_size", self.font_size, 8, 24)?;
        range("bar.icon_size", self.icon_size, 8, 24)?;
        if let Some(max) = self.max_icons {
            range("bar.max_icons", max, 0, 16)?;
        }
        let mut seen = HashSet::new();
        let modules = self.modules();
        for zone in BarZone::ALL {
            for &module in modules.zone(zone) {
                if !seen.insert(module) {
                    return Err(Error(format!(
                        "duplicate module {:?} in bar.{}",
                        module.as_str(),
                        zone.key()
                    )));
                }
            }
        }
        let mut monitors = HashSet::new();
        for &index in &self.hidden_monitors {
            if !monitors.insert(index) {
                return Err(Error(format!(
                    "duplicate monitor index {index} in bar.hidden_monitors"
                )));
            }
        }
        Ok(())
    }
}

pub(crate) fn range<T: PartialOrd + std::fmt::Display>(
    field: &str,
    value: T,
    min: T,
    max: T,
) -> Result<(), Error> {
    if !(&min..=&max).contains(&&value) {
        return Err(Error(format!(
            "invalid {field}: {value} (expected {}..={})",
            min, max
        )));
    }
    Ok(())
}
