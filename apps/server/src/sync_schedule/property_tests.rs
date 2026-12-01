use super::*;
use crate::unit_tests::property_tests::property_config;
use proptest::prelude::*;

/// Clock changes in 2026, as UTC milliseconds: clocks going back in New
/// York, London, Berlin and Lord Howe Island (a half-hour change), and
/// forward in New York and London.
const CLOCK_CHANGES: &[(&str, u64)] = &[
    ("America/New_York", 1_793_512_800_000),
    ("Europe/London", 1_792_890_000_000),
    ("Europe/Berlin", 1_792_890_000_000),
    ("Australia/Lord_Howe", 1_775_314_800_000),
    ("America/New_York", 1_772_953_200_000),
    ("Europe/London", 1_774_746_000_000),
    ("Asia/Kolkata", 1_780_000_000_000),
];

fn local(instant: u64, zone: Tz) -> DateTime<Tz> {
    utc_at(instant).unwrap().with_timezone(&zone)
}

proptest! {
    #![proptest_config(property_config())]

    // 204cf3d6: a nightly rule runs once per local night. Around a clock
    // change the next run is still in the future, is the first time the
    // clock shows that reading, and the run after it is on another night.
    #[test]
    fn a_nightly_rule_never_runs_twice_in_one_local_night(
        change in prop::sample::select(CLOCK_CHANGES),
        around_ms in -3 * 3_600_000i64..3 * 3_600_000,
        hour in 0u32..4,
        minute in 0u32..60,
    ) {
        let (zone_name, change_at) = change;
        let zone: Tz = zone_name.parse().unwrap();
        let rule = format!("{hour:02}:{minute:02}");
        let now = change_at.checked_add_signed(around_ms).unwrap();

        let Ok(next) = next_occurrence(&rule, zone_name, now) else {
            return Err(TestCaseError::fail("no next run"));
        };
        prop_assert!(next > now);
        let first_reading = zone
            .from_local_datetime(&local(next, zone).naive_local())
            .earliest()
            .unwrap();
        prop_assert_eq!(first_reading, local(next, zone));

        let Ok(after) = next_occurrence(&rule, zone_name, next) else {
            return Err(TestCaseError::fail("no run after the next"));
        };
        prop_assert!(local(after, zone).date_naive() > local(next, zone).date_naive());
    }
}
