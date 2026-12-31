//! Says when something was, as short as possible.

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// How many cells the longest answer of [`when`] has.
pub const WIDEST: usize = 11;

/// The time of today, `yesterday`, or the day. Both times are in seconds since 1970.
pub fn when(time: u64, now: u64, zone: &TimeZone) -> String {
    let place = |time: u64| {
        let time = i64::try_from(time).ok();
        let time = time.and_then(|time| Timestamp::from_second(time).ok());
        time.map(|time| time.to_zoned_datetime(zone.clone()))
    };
    let (Some(then), Some(now)) = (place(time), place(now)) else {
        return String::new();
    };
    let format = if then.date() == now.date() {
        "%H:%M"
    } else if now.date().yesterday().is_ok_and(|day| day == then.date()) {
        "yesterday"
    } else if then.year() == now.year() {
        "%-d %b"
    } else {
        "%-d %b %Y"
    };
    then.strftime(format).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_as_exact_as_people_need_them() {
        let zone = TimeZone::fixed(jiff::tz::offset(7));
        // Shortly after midnight of the second of March 2026 there, and still the day before in London.
        let now = 1_772_384_700;
        let when = |time: u64| {
            let text = when(time, now, &zone);
            assert!(text.len() <= WIDEST);
            text
        };
        const HOUR: u64 = 60 * 60;
        assert_eq!(when(now), "00:05");
        assert_eq!(when(now + HOUR), "01:05");
        assert_eq!(when(now - HOUR), "yesterday");
        assert_eq!(when(now - 24 * HOUR), "yesterday");
        assert_eq!(when(now - 25 * HOUR), "28 Feb");
        assert_eq!(when(now - 61 * 24 * HOUR), "31 Dec 2025");
        assert_eq!(when(u64::MAX), "");
    }
}
