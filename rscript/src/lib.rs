pub mod ast;
pub mod builtins;
pub mod env;
pub mod eval;
pub mod parser;
pub mod table;
pub mod value;

use std::fmt;

pub use env::Env;
pub use eval::EvalError;
pub use parser::{ParseError, is_incomplete, open_string, to_one_line};
pub use table::{show, table};
pub use value::{Fields, Value};

/// Anything that can go wrong running rscript source.
#[derive(Debug)]
pub enum Error {
    Parse(ParseError),
    Eval(EvalError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Parse(e) => write!(f, "parse error: {e}"),
            Error::Eval(e) => write!(f, "error: {e}"),
        }
    }
}

/// Functions provided by the program embedding rscript, like rshell's `cd`.
///
/// Bind a name to `Value::HostFn(name)` and calls to it go to [`Host::call`].
/// The interpreter borrows the host for the duration of a [`run_with`], so the
/// host can change its own state without any shared ownership.
pub trait Host {
    fn call(&mut self, name: &str, args: Vec<Value>) -> Result<Value, EvalError>;
}

/// For running rscript on its own: there are no host functions.
pub struct NoHost;

impl Host for NoHost {
    fn call(&mut self, name: &str, _args: Vec<Value>) -> Result<Value, EvalError> {
        Err(EvalError(format!("{name}: not available here")))
    }
}

/// A new global scope with the builtin functions defined.
pub fn global_env() -> Env {
    let env = Env::new();
    builtins::register(&env);
    env
}

/// Parses and evaluates `source` in `env`, returning the last statement's
/// value. Top-level `let`s stay defined in `env` for later calls.
pub fn run(source: &str, env: &Env) -> Result<Value, Error> {
    run_with(source, env, &mut NoHost)
}

/// Like [`run`], with `host` providing the `Value::HostFn` functions.
pub fn run_with(source: &str, env: &Env, host: &mut dyn Host) -> Result<Value, Error> {
    let statements = parser::parse(source).map_err(Error::Parse)?;
    eval::eval_program(&statements, env, host).map_err(Error::Eval)
}
