pub mod ast;
pub mod builtins;
pub mod env;
pub mod eval;
pub mod parser;
pub mod value;

use std::fmt;

pub use env::Env;
pub use eval::EvalError;
pub use parser::ParseError;
pub use value::Value;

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

/// A new global scope with the builtin functions defined.
pub fn global_env() -> Env {
    let env = Env::new();
    builtins::register(&env);
    env
}

/// Parses and evaluates `source` in `env`, returning the last statement's
/// value. Top-level `let`s stay defined in `env` for later calls.
pub fn run(source: &str, env: &Env) -> Result<Value, Error> {
    let statements = parser::parse(source).map_err(Error::Parse)?;
    eval::eval_program(&statements, env).map_err(Error::Eval)
}
