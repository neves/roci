use super::{check, generated_case, support, Case};
use std::process::Command;

#[test]
fn waiter_without_id_cannot_repeat_a_create() {
    let case: Case=serde_json::from_value(serde_json::json!({
        "id":"missing-id",
        "argv":["network","drg","create","--compartment-id","example","--wait-for-state","AVAILABLE"],
        "request":{"method":"POST","body":"{\"compartmentId\": \"example\"}","path":"/20160918/drgs","reply":{}},
        "stdout":"","stderr":"missing resource ID for waiter\n","exitCode":1
    })).unwrap();
    check(&case).unwrap();
}

#[test]
fn deletion_waits_for_state_without_repeating_the_delete() {
    let mut case = generated_case("network vcn delete");
    case.argv
        .extend(["--wait-interval-seconds".into(), "0".into()]);
    let request = case.request.as_mut().unwrap();
    request.pages[0].status = Some(200);
    request.pages[0].reply = serde_json::json!({"lifecycleState":"PROVISIONING"});
    let mut first = request.pages[0].clone();
    first.reply = serde_json::json!({"lifecycleState":"TERMINATING"});
    request.pages.insert(0, first);
    check(&case).unwrap();
    case.request.as_mut().unwrap().pages.truncate(1);
    case.argv.extend(["--max-wait-seconds".into(), "0".into()]);
    case.stderr.push_str("Failed to wait until the resource entered the specified state. Please retrieve the resource to find its current state\n");
    case.exit_code = 2;
    check(&case).unwrap();
}

#[test]
fn deletion_poll_only_accepts_not_found_as_success() {
    let mut case = generated_case("network vcn delete");
    let request = case.request.as_mut().unwrap();
    request.pages[0].status = Some(403);
    request.pages[0].reply = serde_json::json!({"code":"Forbidden","message":"denied"});
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args(case.argv);
    let output = support::run(&mut command, request).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("Forbidden"));
}

#[test]
fn a_missing_work_id_does_not_trigger_another_delete() {
    let mut case = generated_case("adm knowledge-base delete");
    let request = case.request.as_mut().unwrap();
    request.work = None;
    request.pages.clear();
    case.stdout="Encountered error while waiting for work request to enter the specified state. Outputting last known resource state\n".into();
    case.stderr.clear();
    check(&case).unwrap();
}

#[test]
fn work_request_timeout_uses_the_original_result() {
    let mut case = generated_case("adm knowledge-base delete");
    case.request.as_mut().unwrap().pages[0].reply["status"] = "IN_PROGRESS".into();
    case.argv.extend(["--max-wait-seconds".into(), "0".into()]);
    case.stderr.push_str("Failed to wait until the work request entered the specified state. Outputting last known resource state\n");
    case.exit_code = 2;
    case.stdout.clear();
    check(&case).unwrap();
}

#[test]
fn work_request_errors_show_the_poll_failure_and_stop() {
    let mut case = generated_case("adm knowledge-base delete");
    let request = case.request.as_mut().unwrap();
    request.pages[0].status = Some(403);
    request.pages[0].reply = serde_json::json!({"code":"Forbidden","message":"denied"});
    let mut command = Command::new(env!("CARGO_BIN_EXE_roci"));
    command
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k == "LLVM_PROFILE_FILE"))
        .args(case.argv);
    let output = support::run(&mut command, request).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Encountered error while waiting for work request"));
    assert!(stderr.contains("Forbidden"));
}

#[test]
fn lookup_wait_preserves_the_reference_argument_error_without_a_poll() {
    let mut case = generated_case("log-analytics lookup delete");
    case.argv
        .extend(["--wait-for-state".into(), "ACCEPTED".into()]);
    case.request.as_mut().unwrap().work = Some("example".into());
    case.stderr="Action completed. Waiting until the work request has entered state: ('ACCEPTED',)\nEncountered error while waiting for work request to enter the specified state. Outputting last known resource state\nTypeError: LogAnalyticsClient.get_config_work_request() missing 1 required positional argument: 'work_request_id'\n".into();
    case.exit_code = 1;
    check(&case).unwrap();
}

#[test]
fn composite_wait_keeps_the_initial_result_on_reference_argument_errors() {
    let mut case = generated_case("budgets budget alert-rule create");
    case.argv
        .extend(["--wait-for-state".into(), "ACTIVE".into()]);
    case.stderr = "Action completed. Waiting until the resource has entered state: ('ACTIVE',)\nEncountered error while waiting for resource to enter the specified state. Outputting last known resource state\nTypeError: BudgetClient.get_alert_rule() missing 1 required positional argument: 'alert_rule_id'\n".into();
    case.exit_code = 1;
    check(&case).unwrap();
}
