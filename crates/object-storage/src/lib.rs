//! Object Storage command group: object metadata, restore, copy and
//! upload behavior, independently buildable and testable. Bulk commands
//! migrate in ticket 10 and remain in the executable until then. This
//! crate depends on the CLI engine and OCI core, never on the
//! executable or sibling command groups.

pub mod copy;
pub mod transfer;

use chrono::{DateTime, NaiveDateTime, Utc};
use roci_cli_engine::output::StdoutError;
use roci_cli_engine::parameters::Values;
use serde_json::{Map, Value};

/// Canonical command paths owned by this group. The executable registers
/// one handler for each; every other leaf keeps its existing owner.
pub const COMMANDS: [&str; 6] = [
    "os object copy",
    "os object head",
    "os object put",
    "os object restore",
    "os object restore-status",
    "os object resume-put",
];

/// Whether this group owns the canonical command path.
pub fn owns(path: &str) -> bool {
    COMMANDS.contains(&path)
}

pub fn head_metadata(response: &ureq::Response) -> Value {
    let mut headers = Map::new();
    for name in response.headers_names() {
        let value = response.all(&name).join(", ");
        headers.insert(name, value.into());
    }
    Value::Object(headers)
}

pub fn restore_status(
    state: Option<&str>,
    time_of_archival: Option<&str>,
    args: &Values,
    now: DateTime<Utc>,
) -> std::result::Result<String, StdoutError> {
    let message = match state.map(str::to_ascii_lowercase).as_deref() {
        None => "Available, this object is available for download.".into(),
        Some("archived") => format!(
            "Archived, this object is not available for download. Use 'oci os object restore -ns {} -bn {} --name {}' command to start restoring the object.",
            args["namespace"][0], args["bucket_name"][0], args["name"][0]
        ),
        Some("restoring") => "Restoring, this object is being restored and will be available for download in about 1 hour from the time you issued the restore command.".into(),
        Some("restored") => {
            let time = time_of_archival.ok_or_else(|| StdoutError("KeyError: 'time-of-archival'".into()))?;
            match NaiveDateTime::parse_from_str(time, "%Y-%m-%dT%H:%M:%S%.3fZ") {
                Ok(archival) => {
                    let remaining = archival.and_utc() - now;
                    let seconds = remaining.num_seconds() - i64::from(remaining.subsec_nanos() < 0);
                    format!(
                        "Restored. You have {} to download the restored object before it is once again archived.",
                        time_remaining(seconds)
                    )
                }
                Err(_) => format!("Restored. The object will be re-archived at {time}."),
            }
        }
        Some(_) => "Unknown".into(),
    };
    Ok(message)
}

fn time_remaining(seconds: i64) -> String {
    let days = seconds.div_euclid(86400);
    let hours = seconds.rem_euclid(86400) / 3600;
    let minutes = seconds.rem_euclid(3600) / 60;
    if days == 0 && hours == 0 && minutes == 0 {
        return "less than 1 minute".into();
    }
    let days_unit = if days == 1 { "day" } else { "days" };
    let hours_unit = if hours == 1 { "hour" } else { "hours" };
    let minutes_unit = if minutes == 1 { "min" } else { "mins" };
    format!("{days} {days_unit} {hours} {hours_unit} {minutes} {minutes_unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_availability_uses_the_remaining_time() {
        let now = DateTime::parse_from_rfc3339("2026-05-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        for (time, remaining) in [
            ("2026-05-01T00:00:15.000Z", "less than 1 minute"),
            ("2026-05-02T01:01:00.000Z", "1 day 1 hour 1 min"),
            ("2026-05-03T02:02:00.000Z", "2 days 2 hours 2 mins"),
        ] {
            let message =
                restore_status(Some("restored"), Some(time), &Values::new(), now).unwrap();
            assert_eq!(message, format!("Restored. You have {remaining} to download the restored object before it is once again archived."));
        }
    }

    #[test]
    fn restore_status_describes_each_object_state() {
        let now = DateTime::parse_from_rfc3339("2026-05-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let args = Values::from([
            ("namespace".into(), vec!["store".into()]),
            ("bucket_name".into(), vec!["bucket".into()]),
            ("name".into(), vec!["object".into()]),
        ]);
        for (state, time, expected) in [
            (
                None,
                None,
                "Available, this object is available for download.",
            ),
            (
                Some("ARCHIVED"),
                None,
                "Archived, this object is not available for download.",
            ),
            (
                Some("RESTORING"),
                None,
                "will be available for download in about 1 hour",
            ),
            (
                Some("RESTORED"),
                Some("unparsed"),
                "Restored. The object will be re-archived at unparsed.",
            ),
            (Some("other"), None, "Unknown"),
        ] {
            let text = restore_status(state, time, &args, now).unwrap();
            assert!(text.contains(expected), "{state:?}: {text}");
        }
        let error = restore_status(Some("restored"), None, &args, now).unwrap_err();
        assert_eq!(error.to_string(), "KeyError: 'time-of-archival'");
    }
    #[test]
    fn group_owns_only_the_migrated_operations() {
        for path in COMMANDS {
            assert!(owns(path), "{path}");
        }
        for path in [
            "os object bulk-delete",
            "os object bulk-upload",
            "os object sync",
            "os object get",
            "os bucket list",
            "iam region list",
        ] {
            assert!(!owns(path), "{path}");
        }
    }
}
