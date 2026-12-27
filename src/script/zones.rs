//! What time it is in other places.

use std::sync::LazyLock;

use jiff::Timestamp;
use jiff::tz::TimeZoneDatabase;

/// Pages cannot open files, so this is a part of the program.
static ZONES: LazyLock<TimeZoneDatabase> = LazyLock::new(TimeZoneDatabase::bundled);

/// The usual spelling of a time zone's name, such as `Europe/Berlin`, if there is such a zone.
pub fn name_of(name: &str) -> Option<String> {
    let zone = ZONES.get(name).ok()?;
    zone.iana_name().map(str::to_owned)
}

pub fn all() -> Vec<String> {
    ZONES.available().map(|name| name.to_string()).collect()
}

/// How many seconds the clocks in a time zone are ahead of UTC, and whether that is summer time. The time
/// is in milliseconds since 1970.
pub fn clocks_in(name: &str, time: f64) -> Option<(i32, bool)> {
    let zone = ZONES.get(name).ok()?;
    let time = Timestamp::from_millisecond(time as i64).unwrap_or(if time < 0.0 {
        Timestamp::MIN
    } else {
        Timestamp::MAX
    });
    let clocks = zone.to_offset_info(time);
    Some((clocks.offset().seconds(), clocks.dst().is_dst()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks_change_with_the_time_zone() {
        let hour = 3600;
        // Noon in January and in July.
        for (name, winter, summer) in [
            ("America/New_York", (-5 * hour, false), (-4 * hour, true)),
            ("Europe/London", (0, false), (hour, true)),
            ("Europe/Dublin", (0, false), (hour, true)),
            ("Australia/Sydney", (11 * hour, true), (10 * hour, false)),
            ("Asia/Ho_Chi_Minh", (7 * hour, false), (7 * hour, false)),
        ] {
            assert_eq!(clocks_in(name, 1_767_960_000_000.0), Some(winter), "{name}");
            assert_eq!(clocks_in(name, 1_783_598_400_000.0), Some(summer), "{name}");
        }
        assert_eq!(clocks_in("Nowhere/Land", 0.0), None);
        // Before there were time zones, clocks followed the sun. Later, the last known rule goes on.
        for time in [-8.64e15, f64::NEG_INFINITY] {
            assert_eq!(
                clocks_in("Europe/Berlin", time),
                Some((53 * 60 + 28, false))
            );
        }
        for time in [8.64e15, f64::INFINITY] {
            assert_eq!(clocks_in("Europe/Berlin", time), Some((hour, false)));
        }
        assert!(clocks_in("Europe/Berlin", f64::NAN).is_some());
    }

    #[test]
    fn names_have_their_usual_spelling() {
        assert_eq!(
            name_of("america/NEW_york").as_deref(),
            Some("America/New_York")
        );
        assert_eq!(name_of("utc").as_deref(), Some("UTC"));
        for name in ["", "Nowhere", "../etc/passwd"] {
            assert_eq!(name_of(name), None);
        }
        assert!(all().iter().any(|name| name == "Asia/Tokyo"));
    }
}
