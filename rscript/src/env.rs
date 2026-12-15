use std::{cell::RefCell, collections::HashMap, fmt, rc::Rc};

use crate::value::Value;

/// A scope of variable bindings, plus the scope it is nested in.
///
/// An `Env` is a shared handle: cloning it gives another handle to the *same*
/// scope (it's an `Rc`), so a closure that captures its environment sees
/// bindings added to it later. That's what lets functions call themselves and
/// each other no matter which one was defined first.
#[derive(Clone, Default)]
pub struct Env(Rc<RefCell<Scope>>);

#[derive(Default)]
struct Scope {
    bindings: HashMap<String, Value>,
    parent: Option<Env>,
}

impl Env {
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a new, empty scope nested inside this one.
    pub fn extend(&self) -> Self {
        Env(Rc::new(RefCell::new(Scope {
            bindings: HashMap::new(),
            parent: Some(self.clone()),
        })))
    }

    /// Looks `name` up in this scope, then in each enclosing scope.
    pub fn get(&self, name: &str) -> Option<Value> {
        let scope = self.0.borrow();
        match scope.bindings.get(name) {
            Some(value) => Some(value.clone()),
            None => scope.parent.as_ref()?.get(name),
        }
    }

    /// Binds `name` in this scope (not in an enclosing one), replacing any
    /// previous binding of the same name in this scope.
    pub fn set(&self, name: impl Into<String>, value: Value) {
        self.0.borrow_mut().bindings.insert(name.into(), value);
    }

    /// Names bound in this scope and every enclosing scope (for completion).
    pub fn names(&self) -> Vec<String> {
        let scope = self.0.borrow();
        let mut names: Vec<String> = scope.bindings.keys().cloned().collect();
        if let Some(parent) = &scope.parent {
            names.extend(parent.names());
        }
        names.sort();
        names.dedup();
        names
    }
}

/// A scope can contain a function whose closure is that same scope, so the
/// derived `Debug` would recurse forever. Print only the names instead.
impl fmt::Debug for Env {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Env").field("names", &self.names()).finish()
    }
}
