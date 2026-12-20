mod support;

use proptest::prelude::*;
use roci_cli_engine::redact::redact;

#[test]
fn diagnostic_fields_are_redacted_once() {
    let fields = (
        prop::sample::select(vec![
            "security_token",
            "Pass_Phrase",
            "AUTHORIZATION",
            "private-key",
            "access_token",
        ]),
        prop::sample::select(vec!["=", " : ", "\t=\t"]),
        prop::sample::select(vec!["", "'", "\""]),
        "[a-zA-Z0-9_-]{1,20}",
        prop::collection::vec(any::<char>(), 0..48),
    );
    support::runner("redact", 101).run(&fields, |(key, sep, quote, token, chars)| {
        let diagnostic = |value: &str| format!(
            "ação: {key}{sep}{quote}{value}{quote}, \"signature\": \"{value}\"\n-----BEGIN RSA PRIVATE KEY-----{value}-----END RSA PRIVATE KEY----- 完"
        );
        let secret = format!("MARKER-{token}");
        let once = redact(&diagnostic(&secret));
        prop_assert!(!once.contains(&secret));
        prop_assert_eq!(&once, &diagnostic("[REDACTED]"));
        prop_assert_eq!(redact(&once), once);
        let safe = format!("operation {token} failed 完");
        prop_assert_eq!(redact(&safe), safe);
        let _ = redact(&chars.into_iter().collect::<String>());
        Ok(())
    }).unwrap();
}
