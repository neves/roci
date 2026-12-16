use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use serde_json::{json, Value};
use std::time::SystemTime;

pub fn format_error(
    error: ureq::Error,
    method: &str,
    service: &str,
    operation: &str,
    request_id: &str,
) -> (bool, Box<dyn std::error::Error>) {
    let ureq::Error::Status(status, response) = error else {
        use std::error::Error;
        let kind = error
            .source()
            .and_then(|e| e.downcast_ref::<std::io::Error>())
            .map(std::io::Error::kind);
        if matches!(
            kind,
            Some(std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)
        ) {
            return (
                true,
                render(
                    "RequestException",
                    json!({
                        "client_version": "Oracle-PythonCLI/3.98.0",
                        "logging_tips": "Please run the OCI CLI command using --debug flag to find more debug information.",
                        "message": "The request timed out. The request may have reached the service and the operation may have completed. Verify the resource state before retrying.",
                        "request_endpoint": null,
                        "target_service": "CLI",
                        "timestamp": DateTime::<Utc>::from(SystemTime::now()).format("%Y-%m-%dT%H:%M:%S%.6f").to_string(),
                        "troubleshooting_tips": "Verify the resource state before retrying. See [https://docs.oracle.com/iaas/Content/API/SDKDocs/clitroubleshooting.htm] for more information about resolving this error. If you are unable to resolve this issue, run this CLI command with --debug option and contact Oracle support and provide them the full error message."
                    }
                    ),
                ),
            );
        }
        return (true, Box::new(error));
    };
    let id = response
        .header("opc-request-id")
        .unwrap_or(request_id)
        .to_owned();
    let endpoint = response.get_url().to_owned();
    let text = response.into_string().unwrap_or_default();
    format_status(status, method, service, operation, &id, &endpoint, text)
}

pub fn format_status(
    status: u16,
    method: &str,
    service: &str,
    operation: &str,
    id: &str,
    endpoint: &str,
    text: String,
) -> (bool, Box<dyn std::error::Error>) {
    let body = serde_json::from_str::<Value>(&text).unwrap_or_else(|_| {
        let message = if method == "HEAD" && text.is_empty() {
            format!("The service returned error code {status}")
        } else {
            text
        };
        json!({"message": message})
    });
    // The SDK reports the request endpoint without its query string.
    let endpoint = match endpoint.split_once('?') {
        Some((path, _)) => path,
        None => endpoint,
    };
    let now = DateTime::<Utc>::from(SystemTime::now());
    let data = json!({
        "client_version":format!("Oracle-PythonSDK/2.194.0, Oracle-PythonCLI/{}",crate::REFERENCE_VERSION),
        "code":body["code"],
        "logging_tips":"Please run the OCI CLI command using --debug flag to find more debug information.",
        "message":body["message"].as_str().map(crate::redact::redact).map(Value::String).unwrap_or_else(|| body["message"].clone()),
        "opc-request-id":id,
        "operation_name":operation,
        "request_endpoint":format!("{method} {endpoint}"),
        "status":status,
        "target_service":service,
        "timestamp":now.to_rfc3339_opts(SecondsFormat::Micros,false),
        "troubleshooting_tips":"See [https://docs.oracle.com/iaas/Content/API/References/apierrors.htm] for more information about resolving this error. If you are unable to resolve this issue, run this CLI command with --debug option and contact Oracle support and provide them the full error message."
    });
    let kind = if matches!(status, 429 | 500..=599) {
        "TransientServiceError"
    } else {
        "ServiceError"
    };
    let retry = matches!(status, 429 | 500 | 502..=599)
        || (status == 409
            && matches!(
                body["code"].as_str(),
                Some("IncorrectState" | "LockConflict")
            ));
    (retry, render(kind, data))
}

fn render(kind: &str, data: Value) -> Box<dyn std::error::Error> {
    let mut buffer = format!("{kind}:\n").into_bytes();
    let indent = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    data.serialize(&mut serde_json::Serializer::with_formatter(
        &mut buffer,
        indent,
    ))
    .expect("JSON value into memory");
    String::from_utf8(buffer).expect("JSON is UTF-8").into()
}

#[cfg(test)]
mod tests {
    use super::format_status;

    #[test]
    fn service_messages_are_redacted() {
        let (_, error) = format_status(
            400,
            "POST",
            "identity",
            "create_user",
            "request-2",
            "https://identity.example/users",
            r#"{"code":"InvalidParameter","message":"bad pass_phrase=MARKER-SECRET"}"#.into(),
        );
        let text = error.to_string();
        assert!(!text.contains("MARKER-SECRET"), "{text}");
        assert!(text.contains("pass_phrase=[REDACTED]"), "{text}");
    }

    #[test]
    fn status_errors_render_without_the_cli() {
        let (retry, error) = format_status(
            404,
            "GET",
            "identity",
            "list_regions",
            "request-1",
            "https://identity.example/regions",
            r#"{"code":"NotAuthorizedOrNotFound","message":"missing"}"#.into(),
        );
        assert!(!retry);
        let text = error.to_string();
        assert!(text.starts_with("ServiceError:\n"), "{text}");
        assert!(text.contains("\"opc-request-id\": \"request-1\""), "{text}");
        let (retry, _) = format_status(
            503,
            "GET",
            "identity",
            "list_regions",
            "r",
            "u",
            String::new(),
        );
        assert!(retry);
    }
}
