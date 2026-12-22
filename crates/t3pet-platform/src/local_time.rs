//! The one local-time question the pet asks: when is 09:00 tomorrow here (#253)? The system's own
//! time zone rules answer it, so a clock change overnight still lands on 09:00.

/// 09:00 on the next local calendar day, in milliseconds since 1970 UTC: T3 Code's own default
/// "Tomorrow". `None` when the system cannot convert the time.
pub fn tomorrow_at_nine(now_ms: u64) -> Option<u64> {
    imp::tomorrow_at_nine(now_ms)
}

#[cfg(windows)]
mod imp {
    use std::ptr;

    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        DYNAMIC_TIME_ZONE_INFORMATION, FileTimeToSystemTime, SystemTimeToFileTime,
        SystemTimeToTzSpecificLocalTimeEx, TzSpecificLocalTimeToSystemTimeEx,
    };

    /// 1601-01-01 to 1970-01-01, in milliseconds.
    const EPOCH_MS: u64 = 11_644_473_600_000;
    const TICKS_PER_MS: u64 = 10_000;
    const DAY_MS: u64 = 86_400_000;

    pub fn tomorrow_at_nine(now_ms: u64) -> Option<u64> {
        in_zone(now_ms, None)
    }

    /// `zone` is `None` for the system's own; the tests pass one with a known clock change.
    pub(super) fn in_zone(
        now_ms: u64,
        zone: Option<&DYNAMIC_TIME_ZONE_INFORMATION>,
    ) -> Option<u64> {
        let zone = zone.map_or(ptr::null(), ptr::from_ref);
        let utc = to_system(now_ms)?;
        let mut local = SYSTEMTIME::default();
        // SAFETY: `zone` is null (the current zone) or a live struct, and both times are live
        // locals of the type the call reads and writes.
        if unsafe { SystemTimeToTzSpecificLocalTimeEx(zone, &utc, &mut local) } == 0 {
            return None;
        }
        // Plain calendar arithmetic on the local date: no zone is involved in finding the next day.
        let mut nine = to_system(to_ms(&local)? + DAY_MS)?;
        nine.wHour = 9;
        nine.wMinute = 0;
        nine.wSecond = 0;
        nine.wMilliseconds = 0;
        let mut at = SYSTEMTIME::default();
        // SAFETY: as above.
        if unsafe { TzSpecificLocalTimeToSystemTimeEx(zone, &nine, &mut at) } == 0 {
            return None;
        }
        to_ms(&at)
    }

    fn to_system(ms: u64) -> Option<SYSTEMTIME> {
        let ticks = ms.checked_add(EPOCH_MS)?.checked_mul(TICKS_PER_MS)?;
        let file = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut time = SYSTEMTIME::default();
        // SAFETY: reads one live `FILETIME` and writes one live `SYSTEMTIME`.
        (unsafe { FileTimeToSystemTime(&file, &mut time) } != 0).then_some(time)
    }

    fn to_ms(time: &SYSTEMTIME) -> Option<u64> {
        let mut file = FILETIME::default();
        // SAFETY: reads one live `SYSTEMTIME` and writes one live `FILETIME`.
        if unsafe { SystemTimeToFileTime(time, &mut file) } == 0 {
            return None;
        }
        let ticks = (u64::from(file.dwHighDateTime) << 32) | u64::from(file.dwLowDateTime);
        (ticks / TICKS_PER_MS).checked_sub(EPOCH_MS)
    }
}

#[cfg(unix)]
mod imp {
    pub fn tomorrow_at_nine(now_ms: u64) -> Option<u64> {
        let now = libc::time_t::try_from(now_ms / 1_000).ok()?;
        // SAFETY: `tm` is plain integers and a pointer, for which all zeroes is a valid value.
        let mut local: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: reads one live `time_t` and writes one live `tm`.
        if unsafe { libc::localtime_r(&now, &mut local) }.is_null() {
            return None;
        }
        // `mktime` carries a day past the month's end, and -1 has it work out summer time itself.
        local.tm_mday += 1;
        local.tm_hour = 9;
        local.tm_min = 0;
        local.tm_sec = 0;
        local.tm_isdst = -1;
        // SAFETY: reads and normalises one live `tm`.
        let at = unsafe { libc::mktime(&mut local) };
        u64::try_from(at).ok()?.checked_mul(1_000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_795_600_800_000; // 2026-11-25T10:00:00Z
    const HOUR: u64 = 3_600_000;

    #[test]
    fn tomorrow_is_a_whole_quarter_hour_within_two_days() {
        for step in 0..48 {
            let now = NOW + step * HOUR;
            let at = tomorrow_at_nine(now).expect("a local time");
            // The next local day starts within 24 hours, and 09:00 is nine hours into it.
            assert!(at > now + 8 * HOUR && at < now + 34 * HOUR, "{now} {at}");
            assert_eq!(at % (HOUR / 4), 0, "every zone is a quarter hour from UTC");
        }
    }

    /// Berlin: UTC+1, and UTC+2 from the last Sunday of March to that of October.
    #[cfg(windows)]
    #[test]
    fn a_clock_change_overnight_still_wakes_at_nine() {
        use windows_sys::Win32::System::Time::{
            DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation,
        };

        let key: Vec<u16> = "W. Europe Standard Time".encode_utf16().collect();
        let zone = (0..)
            .map_while(|index| {
                let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
                // SAFETY: writes one live struct; a non-zero answer is the end of the list.
                (unsafe { EnumDynamicTimeZoneInformation(index, &mut zone) } == 0).then_some(zone)
            })
            .find(|zone| zone.TimeZoneKeyName.starts_with(&key))
            .expect("Windows lists Berlin's zone");
        let at = |now| imp::in_zone(now, Some(&zone));
        // Saturday 28/03/2026 11:00 local (10:00Z): Sunday 09:00 is 07:00Z, 21 hours on.
        assert_eq!(at(1_774_692_000_000), Some(1_774_692_000_000 + 21 * HOUR));
        // Saturday 24/10/2026 12:00 local (10:00Z): Sunday 09:00 is 08:00Z, 22 hours on.
        assert_eq!(at(1_792_836_000_000), Some(1_792_836_000_000 + 22 * HOUR));
        // Just after midnight, tomorrow is still the next calendar day: 26/11 00:30 to 27/11.
        assert_eq!(
            at(1_795_649_400_000),
            Some(1_795_649_400_000 + 32 * HOUR + HOUR / 2)
        );
    }
}
