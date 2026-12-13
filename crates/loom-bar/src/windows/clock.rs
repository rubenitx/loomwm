use std::{rc::Rc, time::Duration};

use loom_config::{BarConfig, ClockFormat, DateFormat};
use windows::{
    Win32::{
        Foundation::SYSTEMTIME,
        Globalization::{
            ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx,
            LOCALE_ITIME, TIME_FORMAT_FLAGS, TIME_NOSECONDS,
        },
        System::SystemInformation::GetLocalTime,
    },
    core::{PCWSTR, w},
};

use crate::presentation::{date_text, time_text};

pub(super) fn local_time(config: &BarConfig, show_clock: bool) -> (Rc<str>, Rc<str>, Duration) {
    // SAFETY: GetLocalTime returns a value and takes no pointers.
    let time = unsafe { GetLocalTime() };
    let (clock, date) = format_sample(&time, config);
    let delay = crate::updates::until_clock_tick(
        time.wSecond,
        time.wMilliseconds,
        show_clock && config.clock_seconds,
    );
    (clock.into(), date.into(), delay)
}

pub(super) fn preview_time(config: &BarConfig) -> (String, String) {
    format_sample(
        &SYSTEMTIME {
            wYear: 2026,
            wMonth: 10,
            wDay: 15,
            wDayOfWeek: 4,
            wHour: 17,
            wMinute: 28,
            wSecond: 36,
            ..Default::default()
        },
        config,
    )
}

fn format_sample(time: &SYSTEMTIME, config: &BarConfig) -> (String, String) {
    let mut hour_minute = [0; 128];
    let mut weekday_date = [0; 128];
    let time_style = if config.clock_format == ClockFormat::Locale && config.clock_seconds {
        let mut mode = [0; 2];
        // SAFETY: Null selects the user's locale, and the short buffer holds the flag and NUL.
        let written = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_ITIME, Some(&mut mode)) };
        if written > 0 && mode[0] == u16::from(b'0') {
            ClockFormat::Hour12
        } else {
            ClockFormat::Hour24
        }
    } else {
        config.clock_format
    };
    let clock_format = match (time_style, config.clock_seconds) {
        (ClockFormat::Locale, _) => PCWSTR::null(),
        (ClockFormat::Hour24, false) => w!("HH':'mm"),
        (ClockFormat::Hour24, true) => w!("HH':'mm':'ss"),
        (ClockFormat::Hour12, false) => w!("h':'mm tt"),
        (ClockFormat::Hour12, true) => w!("h':'mm':'ss tt"),
    };
    let date_format = match config.date_format {
        DateFormat::Short => w!("ddd d MMM"),
        DateFormat::Long => w!("dddd d MMMM yyyy"),
        DateFormat::Iso => w!("yyyy'-'MM'-'dd"),
    };
    // SAFETY: Locale and format pointers are static, and the output buffers are writable.
    let (time_len, date_len) = unsafe {
        (
            GetTimeFormatEx(
                PCWSTR::null(),
                if config.clock_format == ClockFormat::Locale && !config.clock_seconds {
                    TIME_NOSECONDS
                } else {
                    TIME_FORMAT_FLAGS(0)
                },
                Some(time),
                clock_format,
                Some(&mut hour_minute),
            ),
            GetDateFormatEx(
                PCWSTR::null(),
                ENUM_DATE_FORMATS_FLAGS(0),
                Some(time),
                date_format,
                Some(&mut weekday_date),
                PCWSTR::null(),
            ),
        )
    };
    (
        decode(&hour_minute, time_len).unwrap_or_else(|| {
            time_text(
                time.wHour,
                time.wMinute,
                config.clock_seconds.then_some(time.wSecond),
                time_style,
            )
        }),
        (config.date_format != DateFormat::Iso)
            .then(|| decode(&weekday_date, date_len))
            .flatten()
            .unwrap_or_else(|| {
                date_text(
                    [time.wYear, time.wMonth, time.wDay, time.wDayOfWeek],
                    config.date_format,
                )
            }),
    )
}

fn decode(buffer: &[u16], written: i32) -> Option<String> {
    let len = usize::try_from(written).ok()?.checked_sub(1)?;
    String::from_utf16(buffer.get(..len)?).ok()
}
