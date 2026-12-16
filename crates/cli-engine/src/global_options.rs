use std::process::ExitCode;

use crate::Result;

/// Global CLI options, resolved from explicit flags, environment, and rc
/// defaults before any request execution. `client::execute` only consumes
/// the resolved values.
#[derive(Default)]
pub struct Options {
    pub auth: Option<String>,
    pub propagation: Option<String>,
    pub request_id: Option<String>,
    pub pkcs11: crate::pkcs11::Settings,
    pub output: Option<String>,
    pub query: Option<String>,
    pub resolved: Option<std::result::Result<String, String>>,
    pub raw: bool,
    pub debug: bool,
    pub config: Option<String>,
    pub profile: Option<String>,
    pub endpoint: Option<String>,
    pub federation: Option<String>,
    pub cert_bundle: Option<String>,
    pub proxy: Option<String>,
    pub routing: crate::endpoint::Routing,
    pub explicit_dual_stack: bool,
    pub purpose: Option<String>,
    pub region: Option<String>,
    pub connect: i64,
    pub read: i64,
    pub no_retry: bool,
    pub max_retries: i64,
}

pub fn truthy(v: &str) -> bool {
    matches!(
        v.to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "y" | "on" | "t"
    )
}
impl Options {
    pub fn apply_defaults(&mut self, rc: &crate::rc::RcFile, path: &str) {
        let default = |name: &str| rc.value(path, &[name.to_owned()]);
        for (slot, key, name) in [
            (&mut self.region, "OCI_CLI_REGION", "region"),
            (&mut self.endpoint, "OCI_CLI_ENDPOINT", "endpoint"),
            (
                &mut self.federation,
                "OCI_CLI_FEDERATION_ENDPOINT",
                "federation-endpoint",
            ),
        ] {
            if slot.is_none() {
                *slot = std::env::var(key)
                    .ok()
                    .or_else(|| default(name).map(str::to_owned));
            }
        }
        for (slot, name, key) in [
            (
                &mut self.routing.dual,
                "enable-dual-stack",
                "OCI_DUAL_STACK_ENDPOINT_ENABLED",
            ),
            (
                &mut self.routing.realm,
                "realm-specific-endpoint",
                "OCI_REALM_SPECIFIC_SERVICE_ENDPOINT_TEMPLATE_ENABLED",
            ),
        ] {
            *slot |= default(name).map(truthy).unwrap_or_else(|| {
                std::env::var(key).is_ok_and(|v| v.eq_ignore_ascii_case("true"))
            });
        }
        if self.proxy.is_none() {
            self.proxy = rc.setting("proxy").map(str::to_owned);
        }
        if self.query.is_none() {
            self.query = default("query").map(str::to_owned);
        }
        self.resolved = self.query.take().map(|expr| rc.query(expr));
        self.raw |= default("raw_output").is_some_and(truthy);
        if self.output.is_none() {
            self.output = default("output").map(str::to_owned);
        }
        self.debug |= default("debug").is_some_and(truthy);
        if self.cert_bundle.is_none() {
            self.cert_bundle = std::env::var("OCI_CLI_CERT_BUNDLE")
                .ok()
                .or_else(|| default("cert-bundle").map(str::to_owned));
        }
        self.no_retry |= default("no_retry").is_some_and(truthy);
    }

    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self> {
        let mut opts = Self::default();
        // The reference converts root options in declaration order, not
        // argv order, so integer values are validated after the scan.
        let mut integers: [Option<String>; 3] = Default::default();
        while let Some(flag) = args.next() {
            if flag == "--enable-dual-stack" {
                opts.routing.dual = true;
                opts.explicit_dual_stack = true;
                continue;
            }
            if flag == "--realm-specific-endpoint" {
                opts.routing.realm = true;
                continue;
            }
            if matches!(flag.as_str(), "--debug" | "-d") {
                opts.debug = true;
                continue;
            }
            if flag == "--raw-output" {
                opts.raw = true;
                continue;
            }
            if flag == "--no-retry" {
                opts.no_retry = true;
                continue;
            }
            if matches!(
                flag.as_str(),
                "--connection-timeout" | "--read-timeout" | "--max-retries"
            ) {
                let index = match flag.as_str() {
                    "--connection-timeout" => 0,
                    "--read-timeout" => 1,
                    _ => 2,
                };
                integers[index] = Some(args.next().unwrap_or_default());
                continue;
            }
            // The global scanner only forwards known global options and
            // has already validated option arity.
            const SLOTS: &[(&str, usize)] = &[
                ("--profile", 0),
                ("--opc-request-id", 1),
                ("--opc-client-request-id", 1),
                ("--request-id", 1),
                ("--enable-propagation", 2),
                ("--auth", 3),
                ("--config-file", 4),
                ("--region", 5),
                ("--query", 6),
                ("--output", 7),
                ("--proxy", 8),
                ("--auth-purpose", 9),
                ("--cert-bundle", 10),
                ("--federation-endpoint", 11),
                ("--endpoint", 12),
            ];
            let index = SLOTS
                .iter()
                .find(|(name, _)| *name == flag)
                .expect("known global option")
                .1;
            let slot = [
                &mut opts.profile,
                &mut opts.request_id,
                &mut opts.propagation,
                &mut opts.auth,
                &mut opts.config,
                &mut opts.region,
                &mut opts.query,
                &mut opts.output,
                &mut opts.proxy,
                &mut opts.purpose,
                &mut opts.cert_bundle,
                &mut opts.federation,
                &mut opts.endpoint,
            ]
            .into_iter()
            .nth(index)
            .expect("known global option slot");
            *slot = args.next();
        }
        if let Some(value) = opts.auth.as_deref() {
            if !crate::auth::MODES.contains(&value) {
                return Err(format!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for '--auth': '{value}' is not one of '{}'.", crate::auth::MODES.join("', '")).into());
            }
        }
        if let Some(value) = opts.output.as_deref() {
            if !matches!(value, "json" | "table") {
                return Err(format!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for '--output': '{value}' is not one of 'json', 'table'.").into());
            }
        }
        if let Some(value) = opts.propagation.as_deref() {
            if !matches!(value, "True" | "False") {
                return Err(format!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for '--enable-propagation': '{value}' is not one of 'True', 'False'.").into());
            }
        }
        for (flag, raw, slot) in [
            ("--connection-timeout", &integers[0], &mut opts.connect),
            ("--read-timeout", &integers[1], &mut opts.read),
            ("--max-retries", &integers[2], &mut opts.max_retries),
        ] {
            if let Some(value) = raw {
                *slot = value.parse::<i64>().map_err(|_| {
                    format!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for '{flag}': '{value}' is not a valid integer.")
                })?;
            }
        }
        Ok(opts)
    }
}

/// Validate explicit global flag values before command dispatch. The
/// reference parses root options before the leaf, so an invalid global
/// value wins over unknown commands, unknown leaf options and missing
/// required options (but not over the eager `--version`).
pub fn validate(args: Vec<String>) -> std::result::Result<(), ExitCode> {
    let options = match Options::parse(args.into_iter()) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return Err(ExitCode::from(2));
        }
    };
    if options.no_retry && options.max_retries != 0 {
        print!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: The option --max-retries is not applicable when using the --no-retry flag.\n\nFor OCI CLI commands and parameters suggestion, auto completion and other useful features, try the Interactive mode by typing `oci -i`.\n");
        return Err(ExitCode::from(2));
    }
    Ok(())
}

/// Resolve global flags and rc defaults into request options, in the order
/// the reference validates them: flag parsing, propagation values, rc and
/// environment defaults, authentication selection (including PKCS#11
/// settings), then retry-flag conflicts. Diagnostics and exit codes match
/// the invocation flow this was extracted from.
pub fn resolve(
    args: Vec<String>,
    rc: &crate::rc::RcFile,
    display: &str,
) -> std::result::Result<Options, ExitCode> {
    // Global values were validated before dispatch.
    let mut options = Options::parse(args.into_iter()).expect("validated global options");
    options.apply_defaults(rc, display);
    options.auth = Some(crate::auth::select(options.auth, rc, display)?);
    if options.auth.as_deref() == Some("pkcs11") {
        options.pkcs11 = crate::pkcs11::Settings::from_rc(rc);
    }
    if options.no_retry && options.max_retries != 0 {
        print!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: The option --max-retries is not applicable when using the --no-retry flag.\n\nFor OCI CLI commands and parameters suggestion, auto completion and other useful features, try the Interactive mode by typing `oci -i`.\n");
        return Err(ExitCode::from(2));
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_combined_global_options_and_validates_values() {
        fn parse(args: &str) -> Result<Options> {
            Options::parse(args.split_whitespace().map(str::to_owned))
        }
        let opts=parse("--profile demo --opc-request-id id --enable-propagation True --auth instance_principal --config-file config --region iad --query data --output table --proxy http://localhost --auth-purpose SERVICE --cert-bundle ca --federation-endpoint auth --endpoint service --raw-output --no-retry --debug --realm-specific-endpoint --enable-dual-stack --connection-timeout 2 --read-timeout 3 --max-retries 4").unwrap();
        assert_eq!((opts.connect, opts.read, opts.max_retries), (2, 3, 4));
        assert!(opts.debug && opts.raw && opts.no_retry && opts.routing.realm && opts.routing.dual);
        assert_eq!(opts.purpose.as_deref(), Some("SERVICE"));
        assert_eq!(opts.endpoint.as_deref(), Some("service"));
        assert_eq!(opts.profile.as_deref(), Some("demo"));
        assert!(parse("").unwrap().output.is_none());
        assert!(parse("--output wrong").is_err());
        assert!(parse("--read-timeout wrong").is_err());
        assert!(parse("--connection-timeout wrong").is_err());
        assert!(parse("--max-retries wrong").is_err());
        assert!(parse("--auth wrong").is_err());
        assert!(parse("--enable-propagation wrong").is_err());
        // Declaration order wins over argv order for root options.
        let error = parse("--output wrong --auth wrong").err().unwrap();
        assert!(error.to_string().contains("'--auth'"), "{error}");
    }
    #[test]
    fn explicit_flags_win_over_rc_defaults() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("rc");
        std::fs::write(
            &path,
            "[DEFAULT]\nregion=rc-region\noutput=table\nno_retry=true\n",
        )
        .unwrap();
        let mut rc = crate::rc::RcFile::load(Some(path.display().to_string()));
        rc.select(None);
        let mut opts =
            Options::parse(["--region".into(), "flag-region".into()].into_iter()).unwrap();
        opts.apply_defaults(&rc, "iam region list");
        assert_eq!(opts.region.as_deref(), Some("flag-region"));
        assert_eq!(opts.output.as_deref(), Some("table"));
        assert!(opts.no_retry);
    }
}
