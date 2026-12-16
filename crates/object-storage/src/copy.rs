use std::collections::VecDeque;

use roci_cli_engine::operation::Operation;
use roci_cli_engine::output::StdoutError;
use roci_cli_engine::parameters::Values;

/// Source and destination customer-encryption keys for an object copy,
/// applied as headers on the signed copy request.
#[derive(Default)]
pub struct CopyEncryption {
    destination: Option<roci_cli_engine::download::CustomerKey>,
    source: Option<roci_cli_engine::download::CustomerKey>,
}

impl CopyEncryption {
    pub fn load(args: &Values) -> roci_cli_engine::Result<Self> {
        let key = |name| {
            args.get(name)
                .map(|values| roci_cli_engine::download::CustomerKey::load_compatible(&values[0]))
                .transpose()
        };
        Ok(Self {
            destination: key("encryption_key_file")?,
            source: key("source_encryption_key_file")?,
        })
    }

    pub fn apply(&self, mut request: ureq::Request) -> ureq::Request {
        if let Some(key) = &self.destination {
            request = key.apply(request);
        }
        if let Some(key) = &self.source {
            request = key.apply_source(request);
        }
        request
    }
}

/// Namespace parameters still to resolve before the operation can run, in
/// lookup order: the source namespace first, then a copy's destination
/// namespace. Explicit values are never looked up.
pub fn namespace_parameters(
    operation: &Operation,
    namespace: Option<&str>,
    copy: bool,
    params: &Values,
) -> VecDeque<&'static str> {
    let source = if operation.service == "object_storage" && namespace.is_none() {
        operation
            .path_params
            .iter()
            .find_map(|(wire, parameter)| (*wire == "namespaceName").then_some(*parameter))
    } else {
        None
    };
    let destination =
        (copy && !params.contains_key("destination_namespace")).then_some("destination_namespace");
    [source, destination].into_iter().flatten().collect()
}

/// Outcome of binding one resolved namespace.
#[derive(Debug)]
pub enum Bind {
    /// Another namespace lookup remains.
    Pending,
    /// Every lookup is done; route the endpoint for this source namespace.
    Resolved(String),
}

/// Bind one resolved namespace into the parameters. A missing namespace
/// stops before the operation.
pub fn bind_namespace(
    params: &mut Values,
    queue: &mut VecDeque<&'static str>,
    data: &serde_json::Value,
    command: &str,
) -> Result<Bind, StdoutError> {
    let parameter = queue
        .pop_front()
        .expect("bind_namespace called for a queued lookup");
    let Some(namespace) = data.as_str().filter(|namespace| !namespace.is_empty()) else {
        return Err(roci_cli_engine::namespace::missing_namespace(
            command, parameter,
        ));
    };
    params.insert(parameter.into(), vec![namespace.to_owned()]);
    if !queue.is_empty() {
        return Ok(Bind::Pending);
    }
    let source = if parameter == "destination_namespace" {
        params["namespace_name"][0].clone()
    } else {
        namespace.to_owned()
    };
    Ok(Bind::Resolved(source))
}

/// Preparation for `os object copy`: destination defaults, namespace and
/// region resolution, and the signed copy body with its encryption headers.
/// Invalid metadata or encryption input fails here, before any copy request.
pub struct Copy {
    encryption: CopyEncryption,
    default_region: Option<String>,
}

impl Copy {
    pub fn is_copy(operation: &Operation) -> bool {
        operation.service == "object_storage" && operation.name == "copy_object"
    }

    /// Validate the explicit-value combination the reference rejects, before
    /// credentials are loaded.
    pub fn validate(operation: &Operation, args: &Values) -> Result<(), StdoutError> {
        if Self::is_copy(operation)
            && !args.contains_key("destination_region")
            && args.contains_key("namespace_name")
            && args.contains_key("destination_namespace")
        {
            return Err(StdoutError("KeyError: 'config'".into()));
        }
        Ok(())
    }

    /// Start copy preparation: default the destination object name to the
    /// source name, and when namespaces and region are already explicit,
    /// load encryption keys and serialize the body right away. Otherwise
    /// the body is prepared by `finish` after namespace lookups.
    pub fn start(
        operation: &Operation,
        args: &Values,
        params: &mut Values,
    ) -> roci_cli_engine::Result<Option<(Self, Option<Vec<u8>>)>> {
        if !Self::is_copy(operation) {
            return Ok(None);
        }
        params
            .entry("destination_object_name".into())
            .or_insert_with(|| args["source_object_name"].clone());
        let mut copy = Self {
            encryption: CopyEncryption::default(),
            default_region: None,
        };
        let body = if [
            "namespace_name",
            "destination_namespace",
            "destination_region",
        ]
        .iter()
        .all(|name| params.contains_key(*name))
        {
            copy.prepare(operation, params)?
        } else {
            None
        };
        Ok(Some((copy, body)))
    }

    /// The region a copy defaults to when none is supplied: the explicit
    /// or configured region, resolved once credentials are loaded.
    pub fn set_default_region(&mut self, region: Option<String>) {
        self.default_region = region;
    }

    /// Finish preparation after namespace lookups: default the destination
    /// region, then load encryption keys and serialize the copy body.
    pub fn finish(
        &mut self,
        operation: &Operation,
        params: &mut Values,
    ) -> roci_cli_engine::Result<Option<Vec<u8>>> {
        if !params.contains_key("destination_region") {
            let region = self
                .default_region
                .as_ref()
                .ok_or_else(|| StdoutError("KeyError: 'region'".into()))?;
            params.insert("destination_region".into(), vec![region.clone()]);
        }
        self.prepare(operation, params)
    }

    fn prepare(
        &mut self,
        operation: &Operation,
        params: &Values,
    ) -> roci_cli_engine::Result<Option<Vec<u8>>> {
        self.encryption = CopyEncryption::load(params)?;
        Ok(roci_cli_engine::body::serialize(operation, params)?.map(String::into_bytes))
    }

    pub fn apply_encryption(&self, request: ureq::Request) -> ureq::Request {
        self.encryption.apply(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_values(pairs: &[(&str, &str)]) -> Values {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), vec![value.to_string()]))
            .collect()
    }

    fn copy_operation() -> Operation {
        roci_cli_engine::operation::generated("os object copy").unwrap()
    }

    #[test]
    fn explicit_namespaces_without_a_region_are_rejected_early() {
        let operation = copy_operation();
        let args = make_values(&[
            ("namespace_name", "source-ns"),
            ("destination_namespace", "dest-ns"),
        ]);
        let error = Copy::validate(&operation, &args).unwrap_err();
        assert_eq!(error.0, "KeyError: 'config'");
        let args = make_values(&[("namespace_name", "source-ns")]);
        assert!(Copy::validate(&operation, &args).is_ok());
    }

    #[test]
    fn namespace_lookups_run_source_before_destination() {
        let operation = copy_operation();
        let params = make_values(&[]);
        let queue = namespace_parameters(&operation, None, true, &params);
        assert_eq!(
            queue.into_iter().collect::<Vec<_>>(),
            ["namespace_name", "destination_namespace"]
        );
        let params = make_values(&[("destination_namespace", "dest-ns")]);
        let queue = namespace_parameters(&operation, Some("source-ns"), true, &params);
        assert!(queue.is_empty());
    }

    #[test]
    fn destination_defaults_and_body_prepare_after_lookups() {
        let operation = copy_operation();
        let args = make_values(&[
            ("source_object_name", "object-1"),
            ("source_bucket_name", "bucket-1"),
            ("destination_bucket_name", "bucket-2"),
        ]);
        let mut params = args.clone();
        let (mut copy, body) = Copy::start(&operation, &args, &mut params)
            .unwrap()
            .unwrap();
        assert!(body.is_none(), "namespaces are not resolved yet");
        assert_eq!(params["destination_object_name"], ["object-1"]);

        let mut queue = namespace_parameters(&operation, None, true, &params);
        let source = bind_namespace(
            &mut params,
            &mut queue,
            &serde_json::json!("source-ns"),
            "os object copy",
        )
        .unwrap();
        assert!(
            matches!(source, Bind::Pending),
            "destination lookup remains"
        );
        let source = bind_namespace(
            &mut params,
            &mut queue,
            &serde_json::json!("dest-ns"),
            "os object copy",
        )
        .unwrap();
        assert!(matches!(source, Bind::Resolved(ref ns) if ns == "source-ns"));

        copy.set_default_region(Some("iad".into()));
        let body = copy.finish(&operation, &mut params).unwrap().unwrap();
        assert_eq!(params["destination_region"], ["iad"]);
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["destinationNamespace"], "dest-ns");
        assert_eq!(body["destinationRegion"], "iad");
        assert_eq!(body["destinationObjectName"], "object-1");
    }

    #[test]
    fn missing_namespace_and_region_stop_before_copying() {
        let mut params = make_values(&[("namespace_name", "source-ns")]);
        let mut queue = VecDeque::from(["destination_namespace"]);
        let error = bind_namespace(
            &mut params,
            &mut queue,
            &serde_json::json!(""),
            "os object copy",
        )
        .unwrap_err();
        assert!(!error.0.is_empty());

        let operation = copy_operation();
        let args = make_values(&[("source_object_name", "object-1")]);
        let mut params = args.clone();
        let (mut copy, _) = Copy::start(&operation, &args, &mut params)
            .unwrap()
            .unwrap();
        let error = copy.finish(&operation, &mut params).unwrap_err();
        assert_eq!(error.to_string(), "KeyError: 'region'");
    }
}
