//! The clock of the activity statistics: wall time, the local UTC offset and input idleness.

use std::time::{SystemTime, UNIX_EPOCH};

use loom_insights::{Moment, Reading};
use windows::Win32::{
    System::{
        SystemInformation::GetTickCount,
        Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION},
    },
    UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
};

/// Called on focus changes, commands and the 5-minute flush, never on a timer of its own.
pub fn clock() -> Reading {
    let unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64);
    Reading {
        now: Moment {
            unix,
            utc_offset: utc_offset(),
        },
        idle_secs: idle_secs(),
    }
}

/// What `GetTimeZoneInformation` returns while daylight saving time is in effect.
const TIME_ZONE_ID_DAYLIGHT: u32 = 2;

fn utc_offset() -> i32 {
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: the call fills one TIME_ZONE_INFORMATION.
    let kind = unsafe { GetTimeZoneInformation(&mut zone) };
    let extra = if kind == TIME_ZONE_ID_DAYLIGHT {
        zone.DaylightBias
    } else {
        zone.StandardBias
    };
    -(zone.Bias + extra) * 60
}

fn idle_secs() -> u64 {
    let mut input = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: cbSize is set and the struct outlives the call.
    if !unsafe { GetLastInputInfo(&mut input) }.as_bool() {
        return 0;
    }
    // SAFETY: GetTickCount takes no arguments.
    let tick = unsafe { GetTickCount() };
    u64::from(tick.wrapping_sub(input.dwTime) / 1000)
}
