//! One owner per invocation: handlers register under a canonical command
//! path with an owner label, duplicate registration is an error naming
//! both owners, and dispatch invokes the selected handler at most once.
//! Unregistered paths are unsupported. The registered routes and owners
//! can be validated against the expected ownership table so missing,
//! conflicting, or wrong-group registrations fail in tests, before the
//! CLI reaches production, without performing a network request.

use crate::Result;
use std::collections::{BTreeMap, HashMap};

/// A command handler owned by a command group (or the executable's
/// generated-command adapter until its group migrates).
pub trait Handler<C> {
    fn handle(&self, context: C) -> Result<()>;
}

/// Registry of handlers keyed by canonical command path. The engine
/// defines the trait and registry; the executable composes registrations
/// so the engine never imports a command group. Each registration also
/// records its owner label (the owning group, or the generated-command
/// fallback) so ownership can be inspected and validated.
#[derive(Default)]
pub struct Registry<'h, C> {
    handlers: HashMap<&'static str, (&'static str, Box<dyn Handler<C> + 'h>)>,
}

impl<'h, C> Registry<'h, C> {
    pub fn new() -> Self {
        Self {
            handlers: HashMap::new(),
        }
    }

    /// Register the single owner for `path`. Registering a second owner
    /// is a startup error naming both owners, never a silent override.
    pub fn register(
        &mut self,
        path: &'static str,
        owner: &'static str,
        handler: Box<dyn Handler<C> + 'h>,
    ) -> Result<()> {
        if let Some((existing, _)) = self.handlers.get(path) {
            return Err(format!(
                "duplicate handler registration for {path}: already owned by {existing}, cannot also register {owner}"
            )
            .into());
        }
        self.handlers.insert(path, (owner, handler));
        Ok(())
    }

    pub fn contains(&self, path: &str) -> bool {
        self.handlers.contains_key(path)
    }

    /// The actual registered routes and their owners, sorted by path.
    /// This reuses the registration data itself; it is the view tests
    /// cross-check against each group's declared command paths.
    pub fn registered(&self) -> Vec<(&'static str, &'static str)> {
        let mut routes: Vec<_> = self
            .handlers
            .iter()
            .map(|(path, (owner, _))| (*path, *owner))
            .collect();
        routes.sort_unstable();
        routes
    }

    /// Validate the registered routes against the expected
    /// `(path, owner)` table. Every problem is reported on its own
    /// line: a missing registration names the expected group, a
    /// wrong-group registration names both the expected and the
    /// registered owner, a duplicated expectation names both owners,
    /// and an unexpected registration names its owner. An intentional
    /// generated-command fallback is valid by listing it with the
    /// fallback owner label.
    pub fn validate_ownership(&self, expected: &[(&str, &str)]) -> std::result::Result<(), String> {
        let mut problems = Vec::new();
        let mut wanted: BTreeMap<&str, &str> = BTreeMap::new();
        for &(path, owner) in expected {
            match wanted.entry(path) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(owner);
                }
                std::collections::btree_map::Entry::Occupied(entry) => {
                    problems.push(format!(
                        "conflicting expected owners for {path}: {} and {owner}",
                        entry.get()
                    ));
                }
            }
        }
        for (path, owner) in &wanted {
            match self.handlers.get(path) {
                None => problems.push(format!(
                    "missing handler registration for {path}: expected owner {owner}"
                )),
                Some((actual, _)) if actual != owner => problems.push(format!(
                    "wrong owner for {path}: expected {owner}, registered {actual}"
                )),
                Some(_) => {}
            }
        }
        for (path, owner) in self.registered() {
            if !wanted.contains_key(path) {
                problems.push(format!(
                    "unexpected handler registration for {path}: owner {owner} is not an expected owner"
                ));
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("\n"))
        }
    }

    /// Invoke the handler for `path` at most once. `None` means the path
    /// is unsupported (no owner registered).
    pub fn dispatch(&self, path: &str, context: C) -> Option<Result<()>> {
        self.handlers
            .get(path)
            .map(|(_, handler)| handler.handle(context))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    struct Counting {
        calls: Rc<Cell<usize>>,
        fail: bool,
    }

    impl Handler<&str> for Counting {
        fn handle(&self, context: &str) -> Result<()> {
            self.calls.set(self.calls.get() + 1);
            assert_eq!(context, "invocation");
            if self.fail {
                Err("handler failed".into())
            } else {
                Ok(())
            }
        }
    }

    fn counting(calls: Rc<Cell<usize>>, fail: bool) -> Box<dyn Handler<&'static str>> {
        Box::new(Counting { calls, fail })
    }

    #[test]
    fn generated_custom_and_unsupported_through_dispatch() {
        let generated_calls = Rc::new(Cell::new(0));
        let custom_calls = Rc::new(Cell::new(0));
        let mut registry = Registry::new();
        registry
            .register(
                "iam region list",
                "generated",
                counting(generated_calls.clone(), false),
            )
            .unwrap();
        registry
            .register(
                "compute volume-attachment list",
                "roci-compute",
                counting(custom_calls.clone(), true),
            )
            .unwrap();
        // Duplicate registration is an error naming both owners and
        // keeps the first owner.
        let duplicate = registry
            .register(
                "iam region list",
                "roci-compute",
                counting(Rc::new(Cell::new(0)), false),
            )
            .unwrap_err();
        assert_eq!(
            duplicate.to_string(),
            "duplicate handler registration for iam region list: already owned by generated, cannot also register roci-compute"
        );
        assert!(registry.contains("iam region list"));
        assert_eq!(
            registry.registered(),
            [
                ("compute volume-attachment list", "roci-compute"),
                ("iam region list", "generated"),
            ]
        );
        // Selection, execution, and failure each happen at most once.
        registry
            .dispatch("iam region list", "invocation")
            .unwrap()
            .unwrap();
        assert_eq!(generated_calls.get(), 1);
        assert_eq!(custom_calls.get(), 0);
        let error = registry
            .dispatch("compute volume-attachment list", "invocation")
            .unwrap()
            .unwrap_err();
        assert_eq!(error.to_string(), "handler failed");
        assert_eq!(custom_calls.get(), 1);
        // Unsupported paths have no owner.
        assert!(registry
            .dispatch("bogus command here", "invocation")
            .is_none());
    }

    #[test]
    fn ownership_validation_reports_missing_wrong_and_unexpected() {
        let calls = Rc::new(Cell::new(0));
        let mut registry = Registry::new();
        registry
            .register(
                "compute volume-attachment list",
                "roci-object-storage",
                counting(calls.clone(), false),
            )
            .unwrap();
        registry
            .register(
                "os object put",
                "roci-object-storage",
                counting(calls.clone(), false),
            )
            .unwrap();
        registry
            .register(
                "iam availability-domain list",
                "generated",
                counting(calls.clone(), false),
            )
            .unwrap();
        // An intentional generated fallback is valid when expected.
        registry
            .validate_ownership(&[
                ("compute volume-attachment list", "roci-object-storage"),
                ("os object put", "roci-object-storage"),
                ("iam availability-domain list", "generated"),
            ])
            .unwrap();
        // Missing names the expected group, wrong-group names both
        // owners, and an unlisted registration is unexpected. No
        // handler runs and no network request is performed.
        let problems = registry
            .validate_ownership(&[
                ("compute volume-attachment list", "roci-compute"),
                ("db database list", "roci-database"),
                ("os object put", "roci-object-storage"),
            ])
            .unwrap_err();
        assert_eq!(
            problems,
            "wrong owner for compute volume-attachment list: expected roci-compute, registered roci-object-storage\n\
             missing handler registration for db database list: expected owner roci-database\n\
             unexpected handler registration for iam availability-domain list: owner generated is not an expected owner"
        );
        assert_eq!(calls.get(), 0);
        // A duplicated expectation is a conflict showing both owners,
        // even when the two entries agree.
        let conflict = registry
            .validate_ownership(&[
                ("os object put", "roci-object-storage"),
                ("os object put", "roci-compute"),
                ("iam availability-domain list", "generated"),
                ("iam availability-domain list", "generated"),
                ("compute volume-attachment list", "roci-object-storage"),
            ])
            .unwrap_err();
        assert_eq!(
            conflict,
            "conflicting expected owners for os object put: roci-object-storage and roci-compute\n\
             conflicting expected owners for iam availability-domain list: generated and generated"
        );
    }
}
