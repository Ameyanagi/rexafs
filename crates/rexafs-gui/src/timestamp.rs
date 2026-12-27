//! Persist UTC timestamps in the existing project and recovery formats.
//! Only display labels use the computer's local time zone.

use time::{
    OffsetDateTime, UtcDateTime, format_description::well_known::Rfc3339,
    macros::format_description,
};

pub(crate) fn now() -> String {
    format_utc(UtcDateTime::now())
}

/// Keep the numeric UTC offset and groups of three fractional digits. Recovery
/// lists sort the stored text, including timestamps from earlier versions.
pub(crate) fn format_utc(instant: UtcDateTime) -> String {
    let whole = instant
        .format(format_description!(
            "[year]-[month]-[day]T[hour]:[minute]:[second]"
        ))
        .expect("UTC date and time provide every requested field");
    match instant.nanosecond() {
        0 => format!("{whole}+00:00"),
        n if n.is_multiple_of(1_000_000) => format!("{whole}.{:03}+00:00", n / 1_000_000),
        n if n.is_multiple_of(1_000) => format!("{whole}.{:06}+00:00", n / 1_000),
        n => format!("{whole}.{n:09}+00:00"),
    }
}

pub(crate) fn parse(text: &str) -> Option<OffsetDateTime> {
    // The time crate permits any byte between the date and clock. Keep the
    // separators accepted by the desktop's acquisition and project readers.
    if !matches!(text.as_bytes().get(10), Some(b'T' | b't' | b' ')) {
        return None;
    }
    OffsetDateTime::parse(text, &Rfc3339).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_timestamps_keep_legacy_precision_and_sort_order() {
        let mut previous = String::new();
        for (ns, fraction) in [
            (0, ""),
            (123, ".000000123"),
            (20_000, ".000020"),
            (100_000_000, ".100"),
            (100_000_001, ".100000001"),
        ] {
            let instant = UtcDateTime::from_unix_timestamp_nanos(ns).unwrap();
            let text = format_utc(instant);
            assert_eq!(text, format!("1970-01-01T00:00:00{fraction}+00:00"));
            assert_eq!(parse(&text).unwrap().unix_timestamp_nanos(), ns);
            assert!(text > previous);
            previous = text;
        }
    }

    #[test]
    fn acquisition_times_require_offsets_and_compare_by_instant() {
        let utc = parse("2026-09-16T03:00:00.123Z").unwrap();
        assert_eq!(parse("2026-09-16 12:00:00.123+09:00"), Some(utc));
        assert_eq!(parse("2026-09-15t20:00:00.123-07:00"), Some(utc));
        assert!(parse("2026-09-16T03:00:00").is_none());
        assert!(parse("2026-09-16X03:00:00Z").is_none());
    }
}
