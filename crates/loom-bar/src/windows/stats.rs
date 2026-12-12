use windows::Win32::{
    Foundation::FILETIME,
    System::{
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};

use crate::stats::{Battery, CpuTimes, battery, cpu_percent};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Stats {
    pub cpu: Option<u8>,
    pub ram: Option<u8>,
    pub battery: Option<Battery>,
}

#[derive(Default)]
pub(super) struct Sampler {
    previous_cpu: Option<CpuTimes>,
}

impl Sampler {
    pub(super) fn sample(&mut self) -> Stats {
        let current = cpu_times();
        let previous = std::mem::replace(&mut self.previous_cpu, current);
        Stats {
            cpu: previous
                .zip(current)
                .and_then(|(old, new)| cpu_percent(old, new)),
            ram: ram_percent(),
            battery: battery_status(),
        }
    }
}

fn cpu_times() -> Option<CpuTimes> {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    Some(CpuTimes {
        idle: ticks(idle),
        kernel: ticks(kernel),
        user: ticks(user),
    })
}

fn ram_percent() -> Option<u8> {
    let mut memory = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut memory) }.ok()?;
    Some(memory.dwMemoryLoad as u8)
}

fn battery_status() -> Option<Battery> {
    let mut power = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut power) }.ok()?;
    battery(power.BatteryFlag, power.BatteryLifePercent)
}
