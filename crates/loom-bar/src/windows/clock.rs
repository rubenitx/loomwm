use std::rc::Rc;

use windows::{
    Win32::{
        Foundation::SYSTEMTIME,
        Globalization::{
            ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS,
        },
        System::SystemInformation::GetLocalTime,
    },
    core::{PCWSTR, w},
};

use crate::presentation::{clock, clock_line};

// The Windows SDK defines LOCALE_NAME_USER_DEFAULT as a null locale name.
const LOCALE_NAME_USER_DEFAULT: PCWSTR = PCWSTR::null();

pub(super) fn local_time() -> (Rc<str>, std::time::Duration) {
    let time = unsafe { GetLocalTime() };
    let text = localized(&time)
        .unwrap_or_else(|| {
            clock(
                time.wHour,
                time.wMinute,
                time.wDayOfWeek,
                time.wMonth,
                time.wDay,
            )
        })
        .into();
    (
        text,
        crate::updates::until_next_minute(time.wSecond, time.wMilliseconds),
    )
}

fn localized(time: &SYSTEMTIME) -> Option<String> {
    let mut hour_minute = [0; 128];
    let mut weekday_date = [0; 128];
    let (time_len, date_len) = unsafe {
        (
            GetTimeFormatEx(
                LOCALE_NAME_USER_DEFAULT,
                TIME_NOSECONDS,
                Some(time),
                PCWSTR::null(),
                Some(&mut hour_minute),
            ),
            GetDateFormatEx(
                LOCALE_NAME_USER_DEFAULT,
                ENUM_DATE_FORMATS_FLAGS(0),
                Some(time),
                w!("ddd d MMM"),
                Some(&mut weekday_date),
                PCWSTR::null(),
            ),
        )
    };
    Some(clock_line(
        &decode(&hour_minute, time_len)?,
        &decode(&weekday_date, date_len)?,
    ))
}

fn decode(buffer: &[u16], written: i32) -> Option<String> {
    // NLS returns zero on failure; otherwise the count includes the NUL.
    let len = usize::try_from(written).ok()?.checked_sub(1)?;
    String::from_utf16(buffer.get(..len)?).ok()
}
