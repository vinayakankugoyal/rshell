use std::fmt::Display;
use std::rc::Rc;

use indexmap::IndexMap;

use crate::ast::FnDef;
use crate::env::Env;

/// A record's fields, in the order they were written: `{b: 1, a: 2}` stays
/// `b` then `a`. (A `HashMap` would give an arbitrary order, so tables would
/// get shuffled columns and `keys()` an unpredictable list.)
pub type Fields = IndexMap<String, Value>;

#[derive(Debug, Clone)]
pub enum Value {
    Number(f64),
    Boolean(bool),
    Str(String),
    List(Vec<Value>),
    Record(Fields),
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
                        Value::Str(s) => write!(f, "{}", quoted(s))?,
                        _ => write!(f, "{}", item)?,
                    }
                }
                write!(f, "]")
            }
            Value::Record(fields) => {
                write!(f, "{{")?;
                for (i, (key, val)) in fields.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    match val {
                        Value::Str(s) => write!(f, "{}: {}", key, quoted(s))?,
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

/// `s` written as an rscript string literal, the way you'd type it.
pub(crate) fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
