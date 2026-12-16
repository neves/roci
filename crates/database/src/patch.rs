use std::collections::HashMap;

use roci_cli_engine::operation::Operation;
use roci_cli_engine::output::StdoutError;
use roci_cli_engine::parameters::Values;

/// Preflight for database patch commands that accept a database ID: validate
/// the ID, look the database up to resolve its DB Home, then prepare the
/// signed patch request against that home. The shared client issues the
/// lookup first and only sends the patch after `apply` succeeds.
pub struct Preflight;

impl Preflight {
    /// Whether this operation needs the DB Home lookup, and the lookup
    /// operation to run first.
    pub fn start<'a>(
        operation: &Operation,
        reads: &'a HashMap<&str, Operation>,
    ) -> Option<(Self, &'a Operation)> {
        operation
            .lookup_db_home
            .then(|| (Self, &reads["db database get"]))
    }

    /// Reject a blank database ID at the same stage of invocation as before
    /// (after credentials are loaded, before any request is sent).
    pub fn validate(operation: &Operation, args: &Values) -> Result<(), StdoutError> {
        if operation.lookup_db_home && args["database_id"][0].trim().is_empty() {
            return Err(StdoutError(
                "ValueError: Parameter databaseId cannot be None, whitespace or empty string"
                    .into(),
            ));
        }
        Ok(())
    }

    /// Resolve the DB Home from the lookup response and bind it into the
    /// patch parameters, replacing the database ID. A missing home or a
    /// blank home/patch identifier stops before the patch request, with
    /// diagnostics in the reference order.
    pub fn apply(&self, params: &mut Values, data: &serde_json::Value) -> Result<(), StdoutError> {
        let db_home = data["db-home-id"].as_str().ok_or_else(|| {
            StdoutError(
                "ValueError: Parameter dbHomeId cannot be None, whitespace or empty string".into(),
            )
        })?;
        params.remove("database_id");
        params.insert("db_home_id".into(), vec![db_home.into()]);
        if let Some(blank) = ["db_home_id", "patch_id", "patch_history_entry_id"]
            .into_iter()
            .find(|name| {
                params
                    .get(*name)
                    .is_some_and(|values| values[0].trim().is_empty())
            })
        {
            return Err(StdoutError(format!(
                "UsageError: Parameter --{} cannot be whitespace or empty string",
                blank.replace('_', "-")
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn make_values(pairs: &[(&str, &str)]) -> Values {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), vec![value.to_string()]))
            .collect()
    }

    #[test]
    fn resolved_db_home_replaces_the_database_id() {
        let mut params = make_values(&[("database_id", "db-1"), ("patch_id", "patch-1")]);
        Preflight
            .apply(&mut params, &json!({"db-home-id": "home-1"}))
            .unwrap();
        assert_eq!(params["db_home_id"], ["home-1"]);
        assert!(!params.contains_key("database_id"));
        assert_eq!(params["patch_id"], ["patch-1"]);
    }

    #[test]
    fn missing_home_and_blank_identifiers_stop_in_order() {
        let mut params = make_values(&[("database_id", "db-1"), ("patch_id", " ")]);
        let error = Preflight.apply(&mut params, &json!({})).unwrap_err();
        assert!(error.0.contains("dbHomeId"), "{error:?}");

        // The resolved home is checked before the patch identifiers.
        let error = Preflight
            .apply(&mut params, &json!({"db-home-id": " "}))
            .unwrap_err();
        assert!(error.0.contains("--db-home-id"), "{error:?}");

        let error = Preflight
            .apply(&mut params, &json!({"db-home-id": "home-1"}))
            .unwrap_err();
        assert!(error.0.contains("--patch-id"), "{error:?}");
    }
}
