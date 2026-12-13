use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use serde_json::{json, Value};
use std::time::SystemTime;

pub fn format_error(
    error: ureq::Error,
    service: &str,
    operation: &str,
    request_id: &str,
) -> Box<dyn std::error::Error> {
    let ureq::Error::Status(status, response) = error else {
        return Box::new(error);
    };
    let id = response
        .header("opc-request-id")
        .unwrap_or(request_id)
        .to_owned();
    let endpoint = response.get_url().to_owned();
    let text = response.into_string().unwrap_or_default();
    let body = serde_json::from_str::<Value>(&text).unwrap_or_else(|_| json!({"message":text}));
    let now = DateTime::<Utc>::from(SystemTime::now());
    let data = json!({
        "client_version":format!("Oracle-PythonSDK/2.194.0, Oracle-PythonCLI/{}",crate::REFERENCE_VERSION),
        "code":body["code"],
        "logging_tips":"Please run the OCI CLI command using --debug flag to find more debug information.",
        "message":body["message"],
        "opc-request-id":id,
        "operation_name":operation,
        "request_endpoint":format!("GET {endpoint}"),
        "status":status,
        "target_service":service,
        "timestamp":now.to_rfc3339_opts(SecondsFormat::Micros,false),
        "troubleshooting_tips":"See [https://docs.oracle.com/iaas/Content/API/References/apierrors.htm] for more information about resolving this error. If you are unable to resolve this issue, run this CLI command with --debug option and contact Oracle support and provide them the full error message."
    });
    let mut buffer = b"ServiceError:\n".to_vec();
    let indent = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    data.serialize(&mut serde_json::Serializer::with_formatter(
        &mut buffer,
        indent,
    ))
    .expect("JSON value into memory");
    String::from_utf8(buffer).expect("JSON is UTF-8").into()
}
