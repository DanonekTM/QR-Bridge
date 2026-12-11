//! Strict UTC timestamps (`YYYY-MM-DDTHH:MM:SSZ`, optional `.mmm` when formatting logs).
//! Only the form our own release tool writes is accepted: no offsets, no fractions.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Parses `YYYY-MM-DDTHH:MM:SSZ` (years 1970–9999). Returns None for anything else.
pub fn parse(s: &str) -> Option<SystemTime> {
    let b = s.as_bytes();
    if b.len() != 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' || b[19] != b'Z' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        b[r].iter().try_fold(0i64, |acc, &c| c.is_ascii_digit().then(|| acc * 10 + i64::from(c - b'0')))
    };
    let (y, mo, d, h, mi, se) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || d < 1 || h > 23 || mi > 59 || se > 59 {
        return None;
    }
    let days = days_from_civil(y, mo, d);
    if civil_from_days(days) != (y, mo, d) || days < 0 {
        return None; // e.g. Feb 30, or before 1970
    }
    let secs = days * 86_400 + h * 3600 + mi * 60 + se;
    Some(UNIX_EPOCH + Duration::from_secs(secs as u64))
}

fn format_parts(t: SystemTime) -> (String, u32) {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs() as i64;
    let (y, mo, day) = civil_from_days(secs.div_euclid(86_400));
    let r = secs.rem_euclid(86_400);
    (format!("{y:04}-{mo:02}-{day:02}T{:02}:{:02}:{:02}", r / 3600, r / 60 % 60, r % 60), d.subsec_millis())
}

/// `YYYY-MM-DDTHH:MM:SSZ`. Times before 1970 format as the epoch.
pub fn format_seconds(t: SystemTime) -> String {
    format!("{}Z", format_parts(t).0)
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ`, for log lines.
pub fn format_millis(t: SystemTime) -> String {
    let (s, ms) = format_parts(t);
    format!("{s}.{ms:03}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        assert_eq!(parse("1970-01-01T00:00:00Z"), Some(UNIX_EPOCH));
        let t = parse("2026-12-11T12:34:56Z").unwrap();
        assert_eq!(t.duration_since(UNIX_EPOCH).unwrap().as_secs(), 1_796_992_496);
        assert_eq!(format_seconds(t), "2026-12-11T12:34:56Z");
        assert_eq!(format_millis(t + Duration::from_millis(7)), "2026-12-11T12:34:56.007Z");
        assert_eq!(format_seconds(parse("2024-02-29T23:59:59Z").unwrap()), "2024-02-29T23:59:59Z");
    }

    #[test]
    fn roundtrip_many_days() {
        for day in (0..200_000i64).step_by(37) {
            let t = UNIX_EPOCH + Duration::from_secs((day * 86_400 + day % 86_400) as u64);
            assert_eq!(parse(&format_seconds(t)), Some(t));
        }
    }

    #[test]
    fn rejects_everything_else() {
        for bad in [
            "",
            "2026-12-11T12:34:56",
            "2026-12-11T12:34:56+00:00",
            "2026-12-11T12:34:56.000Z",
            "2026-12-11 12:34:56Z",
            "2026-13-01T00:00:00Z",
            "2026-02-30T00:00:00Z",
            "2025-02-29T00:00:00Z",
            "2026-12-00T00:00:00Z",
            "2026-12-11T24:00:00Z",
            "2026-12-11T23:60:00Z",
            "2026-12-11T23:59:60Z",
            "1969-12-31T23:59:59Z",
            "+026-12-11T12:34:56Z",
            "2026-1２-11T12:34:5Z",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
