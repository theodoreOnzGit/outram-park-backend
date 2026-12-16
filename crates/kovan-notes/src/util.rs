//! Small helpers the notes layer shares with the rest of kovan (GitHub
//! #2098). Moved unchanged from `kovan::digitiser` on 2026-12-15:
//! [`utc_now_iso8601`] from `digitiser::dataset`, [`hex_lower`] from
//! `digitiser::raster`, both of which re-export them.

/// Current UTC time as an ISO 8601 string (`YYYY-MM-DDTHH:MM:SSZ`), from the
/// system clock and pure `std` (no chrono dependency). Used by the binaries
/// to stamp `digitised_at` / review times; pass an explicit string instead
/// when reproducible output is needed (the CLI's `--timestamp` flag).
pub fn utc_now_iso8601() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60
    )
}

/// Gregorian calendar date from days since 1970-01-01 (Howard Hinnant's
/// `civil_from_days` algorithm, exact over the full i64 range used here).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // day of era [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // year of era
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // day of year [0, 365]
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Lower-case hex of `bytes`, two digits per byte.
pub fn hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(s, "{b:02x}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Methodology: the clock string's shape, and the calendar algorithm on
    /// two known dates (moved with it from `digitiser::dataset`).
    #[test]
    fn timestamp_format_is_iso8601_utc() {
        let t = utc_now_iso8601();
        assert_eq!(t.len(), 20, "got {t}");
        assert!(t.ends_with('Z') && t.chars().nth(10) == Some('T'));
        // 2026-08-11 is 20676 days after the epoch.
        assert_eq!(civil_from_days(20_676), (2026, 8, 11));
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }

    /// Methodology: hex of known bytes.
    #[test]
    fn hex_is_lower_case_two_digits_per_byte() {
        assert_eq!(hex_lower(&[0x00, 0x0f, 0xab, 0xff]), "000fabff");
    }
}
