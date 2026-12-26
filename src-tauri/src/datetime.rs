use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};

pub const KST: UtcOffset = time::macros::offset!(+9);

pub fn parse(value: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(value, &Rfc3339).ok()
}

pub fn iso(value: OffsetDateTime) -> String {
    value.format(&Rfc3339).unwrap_or_default()
}

pub fn millis(value: OffsetDateTime) -> i64 {
    value.unix_timestamp_nanos().div_euclid(1_000_000) as i64
}

pub fn from_millis(value: i64) -> Option<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(value) * 1_000_000).ok()
}

pub fn now_ms() -> i64 {
    millis(OffsetDateTime::now_utc())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kst_and_utc_keep_the_same_instant_across_new_year() {
        let utc = parse("2026-12-31T15:00:00.123Z").unwrap();
        let local = parse("2027-01-01T00:00:00.123+09:00").unwrap();
        assert_eq!(utc, local);
        assert_eq!(iso(utc.to_offset(KST)), "2027-01-01T00:00:00.123+09:00");
        assert_eq!(from_millis(millis(utc)), Some(utc));
        assert!(parse("invalid date").is_none());
        assert!(from_millis(i64::MAX).is_none());
    }
}
