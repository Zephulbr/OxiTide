//! The local offset from UTC, for the mixes' day (`rules::day_of`): the OS's own answer
//! for one instant, so a daylight-saving change is the OS's rule, not ours.
//!
//! Windows converts the instant with `SystemTimeToTzSpecificLocalTime` (the current time
//! zone and its rules for that year); Linux asks `localtime_r` for `tm_gmtoff` (TZ and
//! the tz database). Elsewhere, or when the OS call fails, the offset is 0 (UTC), as the
//! mixes' day was before it could be set.

/// The local offset from UTC in force at `now` (Unix seconds), in seconds east of UTC.
/// 0 when the OS cannot say.
pub fn local_utc_offset(now: i64) -> i64 {
    platform::offset(now).unwrap_or(0)
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's
/// `days_from_civil`).
pub(crate) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let month = i64::from(month);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The date of a count of days since 1970-01-01 (`civil_from_days`). Only Windows'
/// offset (and the tests) need it; Linux's `localtime_r` answers the offset directly.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Unix seconds of a wall-clock time read as UTC.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn seconds_of(
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> i64 {
    days_from_civil(year, month, day) * 86_400
        + i64::from(hour) * 3_600
        + i64::from(minute) * 60
        + i64::from(second)
}

#[cfg(windows)]
mod platform {
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime;

    use super::{civil_from_days, seconds_of};

    pub fn offset(now: i64) -> Option<i64> {
        let days = now.div_euclid(86_400);
        let within = now.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        let utc = SYSTEMTIME {
            wYear: u16::try_from(year).ok()?,
            wMonth: month as u16,
            wDayOfWeek: 0,
            wDay: day as u16,
            wHour: (within / 3_600) as u16,
            wMinute: (within % 3_600 / 60) as u16,
            wSecond: (within % 60) as u16,
            wMilliseconds: 0,
        };
        let mut local = SYSTEMTIME::default();
        // SAFETY: both pointers are to live SYSTEMTIME values for the call; `None` asks
        // for the current time zone.
        unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut local) }.ok()?;
        let local = seconds_of(
            i64::from(local.wYear),
            u32::from(local.wMonth),
            u32::from(local.wDay),
            u32::from(local.wHour),
            u32::from(local.wMinute),
            u32::from(local.wSecond),
        );
        let offset = local - now;
        // No zone is more than 14 hours from UTC; anything else is a failed conversion.
        (offset.abs() <= 14 * 3_600).then_some(offset)
    }
}

#[cfg(target_os = "linux")]
mod platform {
    pub fn offset(now: i64) -> Option<i64> {
        // Casts through the aliases: both are `i64` on the 64-bit targets the app
        // builds for, where a `From` would be a same-type conversion.
        let time = now as libc::time_t;
        // SAFETY: `tm` is plain data, fully written by `localtime_r` on success; both
        // pointers are to live locals for the call.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let done = unsafe { libc::localtime_r(&time, &mut tm) };
        if done.is_null() {
            return None;
        }
        let offset = tm.tm_gmtoff as i64;
        (offset.abs() <= 14 * 3_600).then_some(offset)
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    pub fn offset(_now: i64) -> Option<i64> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_round_trip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        // 2027-03-28, the spring change the day-boundary tests use.
        assert_eq!(days_from_civil(2027, 3, 28) * 86_400 + 3_600, 1_806_195_600);
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
        for days in (-800_000..800_000).step_by(997) {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
        assert_eq!(seconds_of(2027, 1, 15, 8, 0, 0), 1_800_000_000);
    }

    #[test]
    fn the_os_offset_is_a_real_zone_offset() {
        // Whatever zone this machine is in, the answer is within ±14 h and in whole
        // quarter hours (every zone in use is).
        let offset = local_utc_offset(1_800_000_000);
        assert!(offset.abs() <= 14 * 3_600, "{offset}");
        assert_eq!(offset % 900, 0, "{offset}");
    }
}
