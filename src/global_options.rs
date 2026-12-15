use std::process::ExitCode;

use crate::Result;

/// Global CLI options, resolved from explicit flags, environment, and rc
/// defaults before any request execution. `client::execute` only consumes
/// the resolved values.
#[derive(Default)]
pub struct Options {
    pub auth: Option<String>,
    pub propagation: Option<String>,
    pub(crate) request_id: Option<String>,
    pub pkcs11: crate::pkcs11::Settings,
    pub(crate) output: Option<String>,
    pub(crate) query: Option<String>,
    pub(crate) resolved: Option<std::result::Result<String, String>>,
    pub(crate) raw: bool,
    pub(crate) debug: bool,
    pub(crate) config: Option<String>,
    pub(crate) profile: Option<String>,
    pub(crate) endpoint: Option<String>,
    pub(crate) federation: Option<String>,
    pub(crate) cert_bundle: Option<String>,
    pub(crate) proxy: Option<String>,
    pub(crate) routing: crate::endpoint::Routing,
    pub(crate) explicit_dual_stack: bool,
    pub(crate) purpose: Option<String>,
    pub(crate) region: Option<String>,
    pub(crate) connect: i64,
    pub(crate) read: i64,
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
                let value = args.next().unwrap_or_default();
                let seconds=value.parse::<i64>().map_err(|_|format!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for '{flag}': '{value}' is not a valid integer."))?;
                match flag.as_str() {
                    "--max-retries" => opts.max_retries = seconds,
                    "--connection-timeout" => opts.connect = seconds,
                    _ => opts.read = seconds,
                }
                continue;
            }
            let slot = match flag.as_str() {
                "--profile" => &mut opts.profile,
                "--opc-request-id" | "--opc-client-request-id" | "--request-id" => {
                    &mut opts.request_id
                }
                "--enable-propagation" => &mut opts.propagation,
                "--auth" => &mut opts.auth,
                "--config-file" => &mut opts.config,
                "--region" => &mut opts.region,
                "--query" => &mut opts.query,
                "--output" => &mut opts.output,
                "--proxy" => &mut opts.proxy,
                "--auth-purpose" => &mut opts.purpose,
                "--cert-bundle" => &mut opts.cert_bundle,
                "--federation-endpoint" => &mut opts.federation,
                "--endpoint" => &mut opts.endpoint,
                _ => return Err(format!("unsupported option {flag}").into()),
            };
            // The global scanner has already validated option arity.
            *slot = args.next();
        }
        if let Some(value) = opts.output.as_deref() {
            if !matches!(value, "json" | "table") {
                return Err(format!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for '--output': '{value}' is not one of 'json', 'table'.").into());
            }
        }
        Ok(opts)
    }
}

/// Resolve global flags and rc defaults into request options, in the order
/// the reference validates them: flag parsing, propagation values, rc and
/// environment defaults, authentication selection (including PKCS#11
/// settings), then retry-flag conflicts. Diagnostics and exit codes match
/// the invocation flow this was extracted from.
pub fn resolve(
    args: impl Iterator<Item = String>,
    rc: &crate::rc::RcFile,
    display: &str,
) -> std::result::Result<Options, ExitCode> {
    let mut options = match Options::parse(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return Err(ExitCode::from(2));
        }
    };
    if let Some(value) = options.propagation.as_deref() {
        if !matches!(value, "True" | "False") {
            return Err(crate::parameters::Failure::Usage(format!("Usage: oci [OPTIONS] [COMMAND] [ARGS]...\n\nError: Invalid value for '--enable-propagation': '{value}' is not one of 'True', 'False'.")).report());
        }
    }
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
        let error = parse("--unknown").err().unwrap();
        assert_eq!(error.to_string(), "unsupported option --unknown");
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
