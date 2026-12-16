//! One owner per invocation: handlers register under a canonical command
//! path, duplicate registration is an error, and dispatch invokes the
//! selected handler at most once. Unregistered paths are unsupported.

use crate::Result;
use std::collections::HashMap;

/// A command handler owned by a command group (or the executable's
/// generated-command adapter until its group migrates).
pub trait Handler<C> {
    fn handle(&self, context: C) -> Result<()>;
}

/// Registry of handlers keyed by canonical command path. The engine
/// defines the trait and registry; the executable composes registrations
/// so the engine never imports a command group.
#[derive(Default)]
pub struct Registry<C> {
    handlers: HashMap<&'static str, Box<dyn Handler<C>>>,
}

impl<C> Registry<C> {
    pub fn new() -> Self {
        Self {
            handlers: HashMap::new(),
        }
    }

    /// Register the single owner for `path`. Registering a second owner
    /// is a startup error, never a silent override.
    pub fn register(&mut self, path: &'static str, handler: Box<dyn Handler<C>>) -> Result<()> {
        if self.handlers.contains_key(path) {
            return Err(format!("duplicate handler registration for {path}").into());
        }
        self.handlers.insert(path, handler);
        Ok(())
    }

    pub fn contains(&self, path: &str) -> bool {
        self.handlers.contains_key(path)
    }

    /// Invoke the handler for `path` at most once. `None` means the path
    /// is unsupported (no owner registered).
    pub fn dispatch(&self, path: &str, context: C) -> Option<Result<()>> {
        self.handlers
            .get(path)
            .map(|handler| handler.handle(context))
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

    #[test]
    fn generated_custom_and_unsupported_through_dispatch() {
        let generated_calls = Rc::new(Cell::new(0));
        let custom_calls = Rc::new(Cell::new(0));
        let mut registry = Registry::new();
        registry
            .register(
                "iam region list",
                Box::new(Counting {
                    calls: generated_calls.clone(),
                    fail: false,
                }),
            )
            .unwrap();
        registry
            .register(
                "compute volume-attachment list",
                Box::new(Counting {
                    calls: custom_calls.clone(),
                    fail: true,
                }),
            )
            .unwrap();
        // Duplicate registration is an error and keeps the first owner.
        assert!(registry
            .register(
                "iam region list",
                Box::new(Counting {
                    calls: Rc::new(Cell::new(0)),
                    fail: false,
                }),
            )
            .is_err());
        assert!(registry.contains("iam region list"));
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
}
