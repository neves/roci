use std::time::{Duration, Instant};

use crate::operation::Operation;

#[derive(Debug)]
pub enum Timeout {
    Resource,
    Deletion,
    Work,
}
impl std::fmt::Display for Timeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if matches!(self, Self::Work) {
            return f.write_str("Failed to wait until the work request entered the specified state. Outputting last known resource state");
        }
        if matches!(self, Self::Deletion) {
            return f.write_str("Failed to wait until the resource entered the specified state. Please retrieve the resource to find its current state");
        }
        f.write_str("Failed to wait until the resource entered the specified state. Outputting last known resource state")
    }
}
impl std::error::Error for Timeout {}

/// Which kind of polling a command's waiter performs. This is decided once,
/// from the original operation, and then governs every poll: what to request,
/// which field carries the state, when a missing resource counts as success,
/// and how a timeout or poll failure is reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    WorkRequest,
    Resource,
    Deletion,
}

impl Kind {
    pub fn of(operation: &Operation) -> Self {
        if operation.work_poll.is_some() {
            Self::WorkRequest
        } else if operation.delete_poll.is_some() {
            Self::Deletion
        } else {
            Self::Resource
        }
    }

    pub fn subject(self) -> &'static str {
        match self {
            Self::WorkRequest => "work request",
            Self::Resource | Self::Deletion => "resource",
        }
    }

    fn timeout(self) -> Timeout {
        match self {
            Self::WorkRequest => Timeout::Work,
            Self::Resource => Timeout::Resource,
            Self::Deletion => Timeout::Deletion,
        }
    }
}

/// The poll request chosen for a waiter, resolved from the initial result.
pub struct Plan<'a> {
    /// The operation to poll with. `None` selects the DRG reader fallback,
    /// which the caller resolves from its operation registry.
    pub operation: Option<&'a Operation>,
    /// Identifier parameter to bind before polling, if any.
    pub parameter: Option<(&'static str, String)>,
    /// Poll in the destination region (backup copies read the returned ID
    /// there; an explicit endpoint still wins in the caller).
    pub destination_poll: bool,
}

/// Why a waiter cannot start polling from the initial result.
#[derive(Debug)]
pub enum Missing {
    WorkRequestId,
    ResourceId,
}

/// Choose what to poll from the initial result, without issuing any request.
/// A missing identifier is reported here so the caller never repeats the
/// original (possibly mutating) request to obtain one.
pub fn plan<'a>(
    operation: &'a Operation,
    data: &serde_json::Value,
    work_id: Option<String>,
) -> Result<Plan<'a>, Missing> {
    if let Some(poll) = operation.work_poll.as_deref() {
        let Some(id) = work_id else {
            return Err(Missing::WorkRequestId);
        };
        return Ok(Plan {
            operation: Some(poll),
            parameter: Some(("work_request_id", id)),
            destination_poll: false,
        });
    }
    if let Some(poll) = operation.delete_poll.as_deref() {
        return Ok(Plan {
            operation: Some(poll),
            parameter: None,
            destination_poll: false,
        });
    }
    if let Some(poll) = operation
        .resource_poll
        .as_deref()
        .filter(|poll| poll.path_params == operation.path_params)
    {
        // Some getters use all of the original path parameters.
        return Ok(Plan {
            operation: Some(poll),
            parameter: None,
            destination_poll: false,
        });
    }
    let Some(id) = data["id"].as_str() else {
        return Err(Missing::ResourceId);
    };
    if let Some(poll) = operation.resource_poll.as_deref() {
        return Ok(Plan {
            operation: Some(poll),
            parameter: Some(("resource_id", id.to_owned())),
            destination_poll: true,
        });
    }
    Ok(Plan {
        operation: None,
        parameter: Some(("drg_id", id.to_owned())),
        destination_poll: false,
    })
}

/// What one poll response means for the waiter.
pub enum Observation {
    /// The resource entered a requested state.
    Reached,
    /// Not there yet; poll again after the pause.
    Again,
    /// The wait budget is exhausted.
    TimedOut,
}

pub struct Waiter {
    pub original: serde_json::Value,
    kind: Kind,
    states: Vec<String>,
    state_field: &'static str,
    start: Instant,
    timeout: Duration,
    interval: Duration,
    delay: Duration,
}
impl Waiter {
    pub fn begin(
        states: &[String],
        kind: Kind,
        state_field: &'static str,
        original: serde_json::Value,
        max: Option<i64>,
        interval: Option<i64>,
    ) -> Self {
        let subject = kind.subject();
        let suffix = if states.len() == 1 { "," } else { "" };
        eprintln!(
            "Action completed. Waiting until the {subject} has entered state: ('{}'{suffix})",
            states.join("', '")
        );
        Self {
            original,
            kind,
            states: states.to_vec(),
            state_field,
            start: Instant::now(),
            timeout: Duration::from_secs(max.unwrap_or(1200).max(0) as u64),
            interval: Duration::from_secs(interval.unwrap_or(30).max(0) as u64),
            delay: Duration::from_secs(1),
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Decide from a poll response whether to finish, poll again, or time
    /// out. Pausing between polls is part of the decision.
    pub fn observe(&mut self, data: &serde_json::Value) -> Observation {
        let key = if self.kind == Kind::Deletion {
            "lifecycleState"
        } else {
            self.state_field
        };
        if self.states.iter().any(|state| data[key] == *state) {
            return Observation::Reached;
        }
        if self.pause() {
            Observation::Again
        } else {
            Observation::TimedOut
        }
    }

    pub fn timeout_error(&self) -> Timeout {
        self.kind.timeout()
    }

    /// A deletion poll that finds the resource gone has succeeded; every
    /// other poll error propagates.
    pub fn accepts_not_found(&self, status: u16) -> bool {
        self.kind == Kind::Deletion && status == 404
    }

    /// Report a poll failure the reference way: announce it, then output the
    /// last known (initial) result. The caller still returns the error.
    pub fn report_error(
        &mut self,
        metadata: Option<serde_json::Value>,
        format: &crate::output::Format,
    ) -> crate::Result<()> {
        eprintln!(
            "Encountered error while waiting for {} to enter the specified state. Outputting last known resource state",
            self.kind.subject()
        );
        crate::output::write_with_metadata(
            &mut std::io::stdout().lock(),
            self.original.take(),
            None,
            metadata.unwrap_or_else(|| serde_json::json!({})),
            format,
        )
    }

    fn pause(&mut self) -> bool {
        let remaining = self.timeout.saturating_sub(self.start.elapsed());
        if remaining.is_zero() {
            return false;
        }
        std::thread::sleep(self.delay.min(self.interval).min(remaining));
        self.delay = self.delay.saturating_mul(2).min(self.interval);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiter(kind: Kind, max: Option<i64>) -> Waiter {
        Waiter {
            original: serde_json::json!({"id": "example"}),
            kind,
            states: vec!["AVAILABLE".into()],
            state_field: "lifecycle-state",
            start: Instant::now(),
            timeout: Duration::from_secs(max.unwrap_or(1200).max(0) as u64),
            interval: Duration::ZERO,
            delay: Duration::from_secs(1),
        }
    }

    #[test]
    fn observation_reads_the_state_field_for_the_kind() {
        let mut resource = waiter(Kind::Resource, None);
        assert!(matches!(
            resource.observe(&serde_json::json!({"lifecycle-state": "AVAILABLE"})),
            Observation::Reached
        ));
        let mut deletion = waiter(Kind::Deletion, Some(0));
        // Deletion polls read lifecycleState, and an exhausted budget times out.
        assert!(matches!(
            deletion.observe(&serde_json::json!({"lifecycle-state": "AVAILABLE"})),
            Observation::TimedOut
        ));
        assert!(matches!(
            deletion.observe(&serde_json::json!({"lifecycleState": "AVAILABLE"})),
            Observation::Reached
        ));
    }

    #[test]
    fn only_deletion_accepts_a_missing_resource() {
        assert!(waiter(Kind::Deletion, None).accepts_not_found(404));
        assert!(!waiter(Kind::Deletion, None).accepts_not_found(403));
        assert!(!waiter(Kind::WorkRequest, None).accepts_not_found(404));
        assert!(!waiter(Kind::Resource, None).accepts_not_found(404));
    }

    #[test]
    fn missing_identifiers_stop_before_any_poll() {
        let work = crate::operation::generated("adm knowledge-base delete").unwrap();
        assert_eq!(Kind::of(&work), Kind::WorkRequest);
        assert!(matches!(
            plan(&work, &serde_json::json!({}), None),
            Err(Missing::WorkRequestId)
        ));
        let planned = plan(&work, &serde_json::json!({}), Some("work-1".into())).unwrap();
        assert_eq!(
            planned.parameter,
            Some(("work_request_id", "work-1".to_owned()))
        );

        let registry = crate::operation::registry();
        let create = &registry["network drg create"];
        assert_eq!(Kind::of(create), Kind::Resource);
        assert!(matches!(
            plan(create, &serde_json::json!({}), None),
            Err(Missing::ResourceId)
        ));
        let planned = plan(create, &serde_json::json!({"id": "drg-1"}), None).unwrap();
        assert_eq!(planned.parameter, Some(("drg_id", "drg-1".to_owned())));
        assert!(planned.operation.is_none());
    }
}
