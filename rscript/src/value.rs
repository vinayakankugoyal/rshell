use std::collections::HashMap;
use std::fmt::Display;
use std::rc::Rc;

use crate::ast::FnDef;
use crate::env::Env;

#[derive(Debug, Clone)]
pub enum Value {
    Number(f64),
    Boolean(bool),
    Str(String),
    List(Vec<Value>),
    Record(HashMap<String, Value>),
    /// A function and the scope it was created in. Both are shared handles,
    /// so copying a function value is cheap.
    Fn {
        def: Rc<FnDef>,
        closure: Env,
    },
    BuiltinFn(String),
    /// A function provided by the program embedding rscript; calling it
    /// calls [`crate::Host::call`] with this name.
    HostFn(String),
    Nil,
}

impl Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Number(n) => {
                if *n == n.floor() && n.is_finite() {
                    write!(f, "{}", *n as i64)
                } else {
                    write!(f, "{}", n)
                }
            }
            Value::Boolean(b) => write!(f, "{}", b),
            Value::Str(s) => write!(f, "{}", s),
            Value::List(items) => {
                write!(f, "[")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    match item {
                        Value::Str(s) => write!(f, "\"{}\"", s)?,
                        _ => write!(f, "{}", item)?,
                    }
                }
                write!(f, "]")
            }
            Value::Record(fields) => {
                write!(f, "{{")?;
                let mut keys: Vec<&String> = fields.keys().collect();
                keys.sort();
                for (i, key) in keys.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    let val = &fields[*key];
                    match val {
                        Value::Str(s) => write!(f, "{}: \"{}\"", key, s)?,
                        _ => write!(f, "{}: {}", key, val)?,
                    }
                }
                write!(f, "}}")
            }
            Value::Fn { def, .. } => write!(f, "fn({})", def.params.join(", ")),
            Value::BuiltinFn(name) | Value::HostFn(name) => write!(f, "<builtin:{}>", name),
            Value::Nil => write!(f, "nil"),
        }
    }
}
