mod support;

use proptest::prelude::*;
use roci_cli_engine::{
    parameters::{parse, Failure, Values},
    rc::RcFile,
};

fn convert(command: &str, args: &[&str]) -> Result<Values, Failure> {
    parse(
        command,
        command,
        &RcFile::default(),
        args.iter().map(|s| s.to_string()),
        false,
        false,
    )
}

#[test]
fn typed_options_follow_their_recorded_contracts() {
    let count = prop_oneof![
        prop::sample::select(vec![-1i64, 0, 1, 1000, 1001, i64::MAX]),
        1i64..=1000
    ];
    let boolean = prop::sample::select(vec![
        (" YeS ", "true"),
        ("1", "true"),
        ("", "false"),
        ("oFF", "false"),
        ("0", "false"),
    ]);
    let cases = (count, boolean, -9999i32..10000, any::<bool>());
    support::runner("parameters", 106)
        .run(&cases, |(n, (raw, canonical), units, asc)| {
            let digits = format!(" {n:+} ");
            let result = convert(
                "os object get",
                &[
                    "--bucket-name=b",
                    "--name=k",
                    "--file=-",
                    "--parallel-download-count",
                    &digits,
                ],
            );
            if (1..=1000).contains(&n) {
                let values = result.unwrap();
                prop_assert_eq!(&values["parallel_download_count"][0], &n.to_string());
            } else {
                let expected = format!(": {n} is not in the range 1<=x<=1000.");
                prop_assert!(
                    matches!(result, Err(Failure::Usage(ref e)) if e.ends_with(&expected))
                );
            }
            let values = convert(
                "ce cluster get",
                &["--cluster-id=id", "--should-include-oidc-config-file", raw],
            )
            .unwrap();
            prop_assert_eq!(&values["should_include_oidc_config_file"][0], canonical);
            let decimal = format!(" {units}.250 ");
            let order = if asc { "aSc" } else { "dEsC" };
            let values = convert(
                "ocvs byol list",
                &[
                    "--compartment-id=c",
                    "--available-units-greater-than-or-equal-to",
                    &decimal,
                    "--sort-order",
                    order,
                ],
            )
            .unwrap();
            let expected = format!("{units}.25");
            prop_assert_eq!(
                &values["available_units_greater_than_or_equal_to"][0],
                &expected
            );
            prop_assert_eq!(&values["sort_order"][0], if asc { "ASC" } else { "DESC" });
            Ok(())
        })
        .unwrap();
}

#[test]
fn omitted_boolean_and_invalid_values() {
    let omitted = convert("ce cluster get", &["--cluster-id=id"]).unwrap();
    assert!(!omitted.contains_key("should_include_oidc_config_file"));
    for (command, args, reason) in [
        (
            "os object get",
            ["--parallel-download-count", "9223372036854775808"],
            "is not a valid integer",
        ),
        (
            "ocvs byol list",
            ["--available-units-greater-than-or-equal-to", "oops"],
            "is not a valid float",
        ),
        (
            "ce cluster get",
            ["--should-include-oidc-config-file", "maybe"],
            "is not a valid boolean",
        ),
        (
            "ocvs byol list",
            ["--sort-order", "other"],
            "invalid choice",
        ),
    ] {
        assert!(matches!(convert(command, &args), Err(Failure::Usage(e)) if e.contains(reason)));
    }
}

#[test]
fn typed_error_precedes_unexpected_argument() {
    // The executable replay of two-extra-and-invalid-int also checks exit 2
    // and the absence of a request. Vary position and inline spelling here.
    for args in [
        vec!["extra", "--limit", "bad"],
        vec!["--limit=bad", "extra"],
    ] {
        let Err(Failure::Usage(message)) = convert("os bucket list", &args) else {
            panic!("expected usage error");
        };
        assert_eq!(message, "Usage: oci os bucket list [OPTIONS]\n\nError: Invalid value for '--limit': 'bad' is not a valid integer.");
    }
}
