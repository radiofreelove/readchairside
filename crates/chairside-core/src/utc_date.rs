//! Pure, deterministic ISO-8601 / RFC-3339 UTC calendar date and epoch parser.
//!
//! Uses zero system clock syscalls (`SystemTime`, `Instant`, `mach_absolute_time`),
//! keeping `chairside-core` 100% side-effect-free and clean of Apple `ITMS-91053`
//! Required Reason API flags.

const MONTH_ABBREVS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Parsed UTC civil date and Unix epoch timestamp in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ParsedUtcTimestamp {
    pub epoch_seconds: i64,
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl ParsedUtcTimestamp {
    /// Formats as `"Jan 17, 2025"` matching `Story.formatCalendarDate` in `chairside`.
    #[must_use]
    pub fn format_calendar_date(self) -> String {
        let idx = usize::from(self.month.saturating_sub(1));
        let month_name = MONTH_ABBREVS.get(idx).copied().unwrap_or("Jan");
        format!("{month_name} {}, {}", self.day, self.year)
    }
}

const fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

const fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Howard Hinnant's `days_from_civil` (days relative to `1970-01-01`).
const fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let y = (year as i64) - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + (day as i64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Howard Hinnant's `civil_from_days` (converts days since `1970-01-01` back to `(year, month, day)`).
const fn civil_from_days(days_since_epoch: i64) -> (i32, u8, u8) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let final_y = y + if m <= 2 { 1 } else { 0 };
    (final_y as i32, m as u8, d as u8)
}

fn parse_ascii_u32(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() {
        return None;
    }
    let mut acc: u32 = 0;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        acc = acc.checked_mul(10)?.checked_add(u32::from(b - b'0'))?;
    }
    Some(acc)
}

/// Parses an ISO-8601 date (`YYYY-MM-DD`) or RFC-3339 timestamp (`YYYY-MM-DDTHH:MM:SS[.sss][Z|±HH:MM]`)
/// into a normalized UTC calendar date and Unix epoch seconds.
#[must_use]
pub fn parse_utc_timestamp(raw: &str) -> Option<ParsedUtcTimestamp> {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }

    let year_u32 = parse_ascii_u32(bytes.get(0..4)?)?;
    let year = i32::try_from(year_u32).ok()?;
    if !(1..=9999).contains(&year) {
        return None;
    }
    let month = u8::try_from(parse_ascii_u32(bytes.get(5..7)?)?).ok()?;
    if !(1..=12).contains(&month) {
        return None;
    }
    let day = u8::try_from(parse_ascii_u32(bytes.get(8..10)?)?).ok()?;
    let max_day = days_in_month(year, month);
    if day == 0 || day > max_day {
        return None;
    }

    let base_days = days_from_civil(year, month, day);
    if bytes.len() == 10 {
        return Some(ParsedUtcTimestamp {
            epoch_seconds: base_days * 86_400,
            year,
            month,
            day,
        });
    }

    let sep = *bytes.get(10)?;
    if sep != b'T' && sep != b't' && sep != b' ' {
        return None;
    }

    // Parse HH:MM[:SS[.fff]][Z|±HH[:MM]]
    let rest = bytes.get(11..)?;
    if rest.len() < 5 || rest.get(2) != Some(&b':') {
        return None;
    }
    let hour = parse_ascii_u32(rest.get(0..2)?)?;
    let minute = parse_ascii_u32(rest.get(3..5)?)?;
    if hour > 23 || minute > 59 {
        return None;
    }

    let mut idx = 5;
    let mut second: u32 = 0;
    if rest.get(idx) == Some(&b':') {
        idx += 1;
        let sec_slice = rest.get(idx..idx + 2)?;
        second = parse_ascii_u32(sec_slice)?;
        if second > 60 {
            return None;
        }
        second = second.min(59);
        idx += 2;

        if matches!(rest.get(idx), Some(b'.' | b',')) {
            idx += 1;
            let frac_start = idx;
            while let Some(&ch) = rest.get(idx) {
                if ch.is_ascii_digit() {
                    idx += 1;
                } else {
                    break;
                }
            }
            if idx == frac_start {
                return None;
            }
        }
    }

    let tz = rest.get(idx..)?.trim_ascii();
    let offset_seconds: i64 = if tz.is_empty() || tz == b"Z" || tz == b"z" {
        0
    } else {
        let sign: i64 = match tz.first().copied() {
            Some(b'+') => 1,
            Some(b'-') => -1,
            _ => return None,
        };
        let tz_digits = tz.get(1..)?;
        let (off_h, off_m) = if tz_digits.len() == 2 {
            (parse_ascii_u32(tz_digits)?, 0)
        } else if tz_digits.len() == 4 {
            (
                parse_ascii_u32(tz_digits.get(0..2)?)?,
                parse_ascii_u32(tz_digits.get(2..4)?)?,
            )
        } else if tz_digits.len() == 5 && tz_digits.get(2) == Some(&b':') {
            (
                parse_ascii_u32(tz_digits.get(0..2)?)?,
                parse_ascii_u32(tz_digits.get(3..5)?)?,
            )
        } else {
            return None;
        };
        if off_h > 23 || off_m > 59 {
            return None;
        }
        sign * (i64::from(off_h) * 3600 + i64::from(off_m) * 60)
    };

    let local_seconds =
        base_days * 86_400 + i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second);
    let utc_epoch = local_seconds - offset_seconds;
    let utc_days = utc_epoch.div_euclid(86_400);
    let (utc_y, utc_m, utc_d) = civil_from_days(utc_days);

    Some(ParsedUtcTimestamp {
        epoch_seconds: utc_epoch,
        year: utc_y,
        month: utc_m,
        day: utc_d,
    })
}

/// Formats an ISO-8601 date or timestamp into a readable UTC calendar date (`"Jan 17, 2025"`).
#[must_use]
pub fn format_iso_calendar_date(raw: &str) -> Option<String> {
    parse_utc_timestamp(raw).map(ParsedUtcTimestamp::format_calendar_date)
}
