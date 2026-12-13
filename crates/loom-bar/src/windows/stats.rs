use windows::Win32::{
    Foundation::FILETIME,
    System::{
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};

use crate::stats::{Battery, CpuTimes, FailureNotice, battery, cpu_percent};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Stats {
    pub cpu: Option<u8>,
    pub ram: Option<u8>,
    pub battery: Option<Battery>,
}

#[derive(Default)]
pub(super) struct Sampler {
    previous_cpu: Option<CpuTimes>,
    ram_notice: FailureNotice,
    power_notice: FailureNotice,
}

impl Sampler {
    pub(super) fn sample(&mut self, cpu: bool, ram: bool, battery: bool) -> Stats {
        let current = cpu.then(cpu_times).flatten();
        let previous = std::mem::replace(&mut self.previous_cpu, current);
        Stats {
            cpu: previous
                .zip(current)
                .and_then(|(old, new)| cpu_percent(old, new)),
            ram: ram
                .then(|| {
                    self.ram_notice.sample(ram_percent(), |error| {
                        log::warn!("could not sample RAM usage: {error}");
                    })
                })
                .flatten(),
            battery: battery
                .then(|| {
                    self.power_notice
                        .sample(battery_status(), |error| {
                            log::warn!("could not sample battery status: {error}");
                        })
                        .flatten()
                })
                .flatten(),
        }
    }
}

fn cpu_times() -> Option<CpuTimes> {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: Each output points to a separate, writable FILETIME.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    Some(CpuTimes {
        idle: ticks(idle),
        kernel: ticks(kernel),
        user: ticks(user),
    })
}

fn ram_percent() -> windows::core::Result<u8> {
    let mut memory = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: The initialized structure has the required size in dwLength.
    unsafe { GlobalMemoryStatusEx(&mut memory) }?;
    Ok(memory.dwMemoryLoad as u8)
}

fn battery_status() -> windows::core::Result<Option<Battery>> {
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: The output points to a live, writable SYSTEM_POWER_STATUS.
    unsafe { GetSystemPowerStatus(&mut power) }?;
    Ok(battery(power.BatteryFlag, power.BatteryLifePercent))
}
