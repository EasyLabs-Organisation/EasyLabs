//! The time of this computer, asked of the operating system.
//!
//! EasyLabs writes moments in world time (UTC) into its files and shows them in the time of the
//! computer. How far that is ahead of world time depends on the moment, because of daylight
//! saving, so it is asked for each moment.
//!
//! On Windows through `SystemTimeToTzSpecificLocalTimeEx`, on Linux and macOS through
//! `localtime_r` of the C library, which the standard library links. Elsewhere nothing is known.

/// How far the time of this computer is ahead of world time (UTC), in seconds, at the moment
/// `unix_seconds` after 1970-01-01 00:00:00 UTC: with the rules of daylight saving of that moment,
/// not of today. It is negative west of Greenwich.
///
/// `None` where this system cannot be asked, and for a moment it has no calendar for.
pub fn local_offset_seconds(unix_seconds: i64) -> Option<i64> {
    offset(unix_seconds)
}

#[cfg(windows)]
fn offset(unix_seconds: i64) -> Option<i64> {
    use std::ptr::null;
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx,
    };

    /// A `FILETIME` counts steps of 100 nanoseconds from 1601-01-01.
    const STEPS_PER_SECOND: i64 = 10_000_000;
    /// The seconds from 1601-01-01 to 1970-01-01.
    const SECONDS_BEFORE_1970: i64 = 11_644_473_600;

    let utc_steps = unix_seconds
        .checked_add(SECONDS_BEFORE_1970)?
        .checked_mul(STEPS_PER_SECOND)?;
    let halves = u64::try_from(utc_steps).ok()?;
    let utc_file = FILETIME {
        dwLowDateTime: halves as u32,
        dwHighDateTime: (halves >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    let mut local_file = FILETIME::default();
    // SAFETY: every pointer points to a value of the type the call expects, which lives for the
    // whole call; Windows keeps none of them. A null time zone stands for the one the computer is
    // set to, as the documentation of SystemTimeToTzSpecificLocalTimeEx allows.
    let answered = unsafe {
        FileTimeToSystemTime(&raw const utc_file, &raw mut utc) != 0
            && SystemTimeToTzSpecificLocalTimeEx(null(), &raw const utc, &raw mut local) != 0
            && SystemTimeToFileTime(&raw const local, &raw mut local_file) != 0
    };
    if !answered {
        return None;
    }
    let local_steps =
        (u64::from(local_file.dwHighDateTime) << 32) | u64::from(local_file.dwLowDateTime);
    let ahead = i64::try_from(local_steps).ok()?.checked_sub(utc_steps)?;
    Some(ahead / STEPS_PER_SECOND)
}

#[cfg(all(
    any(target_os = "linux", target_vendor = "apple"),
    target_pointer_width = "64"
))]
fn offset(unix_seconds: i64) -> Option<i64> {
    use std::{
        ffi::{c_char, c_int},
        mem::MaybeUninit,
    };

    /// `struct tm` of `time.h` as glibc, musl and the C library of Apple lay it out on a 64 bit
    /// system: the nine fields of the C standard, then how far the time is ahead of UTC in
    /// seconds (a `long`, 64 bits here) and the name of the zone.
    #[repr(C)]
    struct Parts {
        second: c_int,
        minute: c_int,
        hour: c_int,
        day: c_int,
        month: c_int,
        year: c_int,
        day_of_week: c_int,
        day_of_year: c_int,
        daylight_saving: c_int,
        ahead_of_utc: i64,
        zone: *const c_char,
    }

    unsafe extern "C" {
        /// `localtime_r` of `time.h`; `time_t` is a 64 bit number on these systems.
        fn localtime_r(time: *const i64, parts: *mut Parts) -> *mut Parts;
    }

    let mut parts = MaybeUninit::<Parts>::zeroed();
    // SAFETY: both pointers are valid for the whole call, and `Parts` has room for every field
    // the call writes. The call keeps neither pointer.
    let written = unsafe { localtime_r(&raw const unix_seconds, parts.as_mut_ptr()) };
    if written.is_null() {
        return None;
    }
    // SAFETY: the memory was zeroed before the call, and zero is a value of every field (a null
    // pointer for `zone`), whether the call wrote it or not.
    let parts = unsafe { parts.assume_init() };
    Some(parts.ahead_of_utc)
}

#[cfg(not(any(
    windows,
    all(
        any(target_os = "linux", target_vendor = "apple"),
        target_pointer_width = "64"
    )
)))]
fn offset(_unix_seconds: i64) -> Option<i64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-01-15 and 2026-07-15, both at noon UTC.
    const WINTER_AND_SUMMER: [i64; 2] = [1_768_478_400, 1_784_116_800];

    /// Whether this system is asked at all.
    const ASKED: bool = cfg!(any(
        windows,
        all(
            any(target_os = "linux", target_vendor = "apple"),
            target_pointer_width = "64"
        )
    ));

    #[test]
    fn the_time_of_this_computer_is_quarter_hours_away_from_world_time() {
        for moment in WINTER_AND_SUMMER {
            let ahead = local_offset_seconds(moment);
            assert_eq!(ahead.is_some(), ASKED, "{moment}");
            if let Some(ahead) = ahead {
                assert!(ahead.abs() <= 14 * 3_600, "{ahead}");
                assert_eq!(ahead % (15 * 60), 0, "{ahead}");
            }
        }
    }

    #[test]
    fn a_moment_without_a_calendar_is_not_answered() {
        assert_eq!(local_offset_seconds(i64::MAX), None);
        assert_eq!(local_offset_seconds(i64::MIN), None);
    }
}
