use chrono::{DateTime, NaiveDate, NaiveDateTime, SecondsFormat, Utc};

fn parse(text: &str) -> Option<DateTime<Utc>> {
    let date = text.trim().replace(' ', "T").to_ascii_uppercase();
    if date.len() == 10 {
        return NaiveDate::parse_from_str(&date, "%Y-%m-%d")
            .ok()?
            .and_hms_opt(0, 0, 0)
            .map(|dt| dt.and_utc());
    }
    if date.len() == 16 {
        return NaiveDateTime::parse_from_str(&date, "%Y-%m-%dT%H:%M")
            .ok()
            .map(|dt| dt.and_utc());
    }
    let date = date
        .strip_suffix('Z')
        .map_or_else(|| date.clone(), |s| format!("{s}+0000"));
    for format in ["%Y-%m-%dT%H:%M:%S%.f%z", "%Y-%m-%dT%H:%M%z"] {
        if let Ok(dt) = DateTime::parse_from_str(&date, format) {
            return Some(dt.to_utc());
        }
    }
    None
}

pub fn convert(value: &str) -> Result<String, String> {
    let epoch = !value.is_empty() && value.bytes().all(|c| c.is_ascii_digit());
    let (date, reason) = if epoch {
        let seconds = value.parse().ok().filter(|_: &i64| value.len() > 1);
        (
            seconds.and_then(|s| DateTime::from_timestamp(s, 0)),
            "a value Unix time",
        )
    } else {
        (parse(value), "in a supported datetime format")
    };
    let dt = date.ok_or_else(|| {
        format!(
            "Value {value} is not {reason}. {}\n    ",
            include_str!("../../../data/datetime.txt")
        )
    })?;
    Ok(dt.to_rfc3339_opts(SecondsFormat::Micros, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timestamps_are_normalized_to_utc() {
        for (input, expected) in [
            ("11", "1970-01-01T00:00:11.000000Z"),
            ("2017-09-15", "2017-09-15T00:00:00.000000Z"),
            ("2017-09-15 17:25", "2017-09-15T17:25:00.000000Z"),
            ("2017-09-15T12:35-0800", "2017-09-15T20:35:00.000000Z"),
            (
                "2017-09-15T12:30:00.456789-08:00",
                "2017-09-15T20:30:00.456789Z",
            ),
            ("2017-09-15T20:30:00Z", "2017-09-15T20:30:00.000000Z"),
        ] {
            assert_eq!(convert(input).unwrap(), expected);
        }
        assert!(convert("oops").is_err());
        assert!(convert("2024-13-01").is_err());
        assert!(convert("0").is_err());
    }
}
