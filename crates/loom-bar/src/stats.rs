#[derive(Clone, Copy)]
pub(crate) struct CpuTimes {
    pub idle: u64,
    pub kernel: u64,
    pub user: u64,
}

pub(crate) fn cpu_percent(previous: CpuTimes, current: CpuTimes) -> Option<u8> {
    let idle = current.idle.checked_sub(previous.idle)?;
    let kernel = current.kernel.checked_sub(previous.kernel)?;
    let user = current.user.checked_sub(previous.user)?;
    // GetSystemTimes includes idle in kernel time.
    let busy = u128::from(kernel.checked_sub(idle)?) + u128::from(user);
    let total = u128::from(kernel) + u128::from(user);
    (busy * 100 + total / 2).checked_div(total).map(|p| p as u8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Battery {
    pub percent: u8,
    pub charging: bool,
}

pub(crate) fn battery(flags: u8, percent: u8) -> Option<Battery> {
    const CHARGING: u8 = 8;
    const NO_BATTERY: u8 = 128;
    const UNKNOWN: u8 = 255;
    (flags != UNKNOWN && flags & NO_BATTERY == 0 && percent <= 100).then_some(Battery {
        percent,
        charging: flags & CHARGING != 0,
    })
}

pub(crate) fn format_percent(percent: Option<u8>) -> String {
    percent.map_or_else(|| "—".to_owned(), |value| format!("{value}%"))
}

/// Keep polling after an error, but report only the first failure for this source.
#[derive(Default)]
pub(crate) struct FailureNotice(bool);

impl FailureNotice {
    pub fn sample<T, E>(&mut self, result: Result<T, E>, report: impl FnOnce(E)) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                if !std::mem::replace(&mut self.0, true) {
                    report(error);
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_sensors_report_the_first_error_without_hiding_recovery() {
        let (mut ram, mut power) = (FailureNotice::default(), FailureNotice::default());
        let mut warnings = Vec::new();
        assert_eq!(
            power.sample(Ok::<_, &str>(None::<Battery>), |e| warnings.push(e)),
            Some(None)
        );
        assert_eq!(
            ram.sample(Err::<u8, _>("RAM failed"), |e| warnings.push(e)),
            None
        );
        assert_eq!(
            ram.sample(Err::<u8, _>("RAM failed again"), |e| warnings.push(e)),
            None
        );
        assert_eq!(ram.sample(Ok(52), |e| warnings.push(e)), Some(52));
        assert_eq!(
            power.sample(Err::<Option<Battery>, _>("power failed"), |e| warnings
                .push(e)),
            None
        );
        assert_eq!(
            ram.sample(Err::<u8, _>("RAM failed after recovery"), |e| warnings
                .push(e)),
            None
        );
        assert_eq!(warnings, ["RAM failed", "power failed"]);
    }

    #[test]
    fn bar_config_defaults_to_showing_stats_and_the_clock() {
        let config = crate::BarConfig::default();
        assert!(config.show_stats);
        assert!(config.show_clock);
    }

    #[test]
    fn cpu_uses_deltas_and_excludes_idle_from_kernel_time() {
        let sample = |idle, kernel, user| CpuTimes { idle, kernel, user };
        let baseline = sample(10_000, 20_000, 30_000);
        assert_eq!(
            cpu_percent(baseline, sample(10_040, 20_060, 30_040)),
            Some(60)
        );
        assert_eq!(
            cpu_percent(baseline, sample(10_100, 20_100, 30_000)),
            Some(0)
        );
        assert_eq!(
            cpu_percent(baseline, sample(10_000, 20_070, 30_030)),
            Some(100)
        );
        assert_eq!(
            cpu_percent(baseline, sample(10_002, 20_003, 30_000)),
            Some(33)
        );
        assert_eq!(
            cpu_percent(baseline, sample(10_001, 20_002, 30_001)),
            Some(67)
        );
        assert_eq!(
            cpu_percent(baseline, sample(10_001, 20_008, 30_000)),
            Some(88)
        );
    }

    #[test]
    fn cpu_rejects_empty_intervals_and_invalid_samples() {
        let sample = |idle, kernel, user| CpuTimes { idle, kernel, user };
        let baseline = sample(10, 20, 30);
        assert_eq!(cpu_percent(baseline, baseline), None);
        assert_eq!(cpu_percent(baseline, sample(9, 21, 31)), None);
        assert_eq!(cpu_percent(baseline, sample(11, 19, 31)), None);
        assert_eq!(cpu_percent(baseline, sample(11, 21, 29)), None);
        assert_eq!(cpu_percent(baseline, sample(12, 21, 31)), None);
        assert_eq!(
            cpu_percent(sample(0, 0, 0), sample(u64::MAX, u64::MAX, u64::MAX)),
            Some(50)
        );
    }

    #[test]
    fn battery_shows_valid_charge_and_reads_the_charging_bit() {
        assert_eq!(
            battery(0, 0),
            Some(Battery {
                percent: 0,
                charging: false
            })
        );
        assert_eq!(
            battery(1, 100),
            Some(Battery {
                percent: 100,
                charging: false
            })
        );
        assert_eq!(
            battery(1 | 8, 77),
            Some(Battery {
                percent: 77,
                charging: true
            })
        );
        assert_eq!(battery(128, 80), None);
        assert_eq!(battery(128 | 8, 80), None);
        assert_eq!(battery(255, 80), None);
        assert_eq!(battery(1, 255), None);
        assert_eq!(battery(1, 101), None);
    }

    #[test]
    fn percentages_are_compact_and_unknown_is_not_reported_as_zero() {
        assert_eq!(format_percent(Some(0)), "0%");
        assert_eq!(format_percent(Some(9)), "9%");
        assert_eq!(format_percent(Some(100)), "100%");
        assert_eq!(format_percent(None), "—");
    }
}
