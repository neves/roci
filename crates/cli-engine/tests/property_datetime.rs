mod support;

use chrono::{DateTime, FixedOffset};
use proptest::prelude::*;
use roci_cli_engine::datetime::convert;

#[test]
fn offset_and_epoch_preserve_the_instant() {
    // Include leap day and midnight on both sides of the Unix day boundary.
    let seconds = prop_oneof![
        Just(10i64),
        Just(951782400),
        Just(1709251199),
        10i64..4102444800
    ];
    let inputs = (
        seconds,
        -48i32..=56,
        prop_oneof![Just(0u32), Just(999999), 0u32..1000000],
    );
    support::runner("datetime", 103)
        .run(&inputs, |(seconds, quarters, micros)| {
            let utc = DateTime::from_timestamp(seconds, micros * 1000).unwrap();
            let expected = format!("{}.{micros:06}Z", utc.format("%Y-%m-%dT%H:%M:%S"));
            let offset = FixedOffset::east_opt(quarters * 900).unwrap();
            let local = utc.with_timezone(&offset);
            for fmt in ["%Y-%m-%dT%H:%M:%S%.6f%:z", "%Y-%m-%dT%H:%M:%S%.6f%z"] {
                prop_assert_eq!(
                    convert(&local.format(fmt).to_string()).unwrap(),
                    expected.as_str()
                );
            }
            prop_assert_eq!(convert(&expected).unwrap(), expected.as_str());
            let epoch = format!("{}.000000Z", utc.format("%Y-%m-%dT%H:%M:%S"));
            prop_assert_eq!(convert(&seconds.to_string()).unwrap(), epoch);
            Ok(())
        })
        .unwrap();
}

#[test]
fn invalid_calendar_dates_retain_the_reference_diagnostic() {
    let cases = (
        1900..2100,
        prop::sample::select(vec!["02-30", "04-31", "00-01", "13-01", "01-00"]),
        prop::collection::vec(any::<char>(), 0..64),
    );
    support::runner("datetime-invalid", 203).run(&cases, |(year, day, chars)| {
        // Pinned dns zone list conversions-4 diagnostic.
        for input in [format!("{year}-{day}"), "oops".into()] {
            let error = convert(&input).unwrap_err();
            let first = format!("Value {input} is not in a supported datetime format. The following datetime formats are supported:");
            prop_assert_eq!(error.lines().next(), Some(first.as_str()));
        }
        let _ = convert(&chars.into_iter().collect::<String>());
        Ok(())
    }).unwrap();
}
