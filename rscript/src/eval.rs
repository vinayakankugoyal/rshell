use std::fmt;
use std::{cell::Cell, rc::Rc};

use crate::Host;
use crate::ast::{BinOp, Expr, UnaryOp};
use crate::env::Env;
use crate::value::{Fields, Value};

#[derive(Debug)]
pub struct EvalError(pub String);

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Evaluates top-level statements directly in `env`, so their `let`s stay
/// defined afterwards (e.g. between REPL lines). Returns the last value.
pub fn eval_program(
    statements: &[Expr],
    env: &Env,
    host: &mut dyn Host,
) -> Result<Value, EvalError> {
    let mut result = Value::Nil;
    for statement in statements {
        result = eval(statement, env, host)?;
    }
    Ok(result)
}

pub fn eval(expr: &Expr, env: &Env, host: &mut dyn Host) -> Result<Value, EvalError> {
    // Evaluating recurses once per level of the expression, and once more per
    // call (see `STACK_RED_ZONE`).
    stacker::maybe_grow(STACK_RED_ZONE, STACK_SEGMENT, || eval_expr(expr, env, host))
}

fn eval_expr(expr: &Expr, env: &Env, host: &mut dyn Host) -> Result<Value, EvalError> {
    match expr {
        Expr::Number(n) => Ok(Value::Number(*n)),
        Expr::Boolean(b) => Ok(Value::Boolean(*b)),
        Expr::Str(s) => Ok(Value::Str(s.clone())),

        Expr::List(items) => {
            let values: Result<Vec<Value>, _> =
                items.iter().map(|item| eval(item, env, host)).collect();
            Ok(Value::List(values?))
        }

        Expr::Record(fields) => {
            let values: Result<Fields, _> = fields
                .iter()
                .map(|(name, expr)| Ok((name.clone(), eval(expr, env, host)?)))
                .collect();
            Ok(Value::Record(values?))
        }

        Expr::Ident(name) => env
            .get(name)
            .ok_or_else(|| EvalError(format!("undefined variable: {}", name))),

        Expr::Let(name, value_expr) => {
            let value = eval(value_expr, env, host)?;
            env.set(name, value);
            Ok(Value::Nil)
        }

        // The closure is a handle to the current scope, not a copy of it, so
        // the function sees its own `let` binding (recursion) and ones made
        // after it (mutual recursion).
        Expr::Fn(def) => Ok(Value::Fn {
            def: Rc::clone(def),
            closure: env.clone(),
        }),

        Expr::Call(func_expr, arg_exprs) => {
            let func = eval(func_expr, env, host)?;
            let args: Result<Vec<Value>, _> =
                arg_exprs.iter().map(|arg| eval(arg, env, host)).collect();
            let args = args?;
            call_function(&func, args, host)
        }

        Expr::Binary(left, op, right) => {
            // Short-circuit for and/or
            if matches!(op, BinOp::And) {
                let left_val = eval(left, env, host)?;
                return if is_truthy(&left_val) {
                    eval(right, env, host)
                } else {
                    Ok(left_val)
                };
            }
            if matches!(op, BinOp::Or) {
                let left_val = eval(left, env, host)?;
                return if is_truthy(&left_val) {
                    Ok(left_val)
                } else {
                    eval(right, env, host)
                };
            }

            let left_val = eval(left, env, host)?;
            let right_val = eval(right, env, host)?;
            eval_binary(op, &left_val, &right_val)
        }

        Expr::Unary(op, expr) => {
            let val = eval(expr, env, host)?;
            eval_unary(op, &val)
        }

        Expr::If(cond, then_expr, else_expr) => {
            let cond_val = eval(cond, env, host)?;
            if is_truthy(&cond_val) {
                eval(then_expr, env, host)
            } else {
                eval(else_expr, env, host)
            }
        }

        Expr::FieldAccess(expr, field) => {
            let val = eval(expr, env, host)?;
            match val {
                Value::Record(fields) => fields
                    .get(field)
                    .cloned()
                    .ok_or_else(|| EvalError(format!("no field '{}' in record", field))),
                _ => Err(EvalError("field access on non-record".to_string())),
            }
        }

        Expr::Index(expr, index_expr) => {
            let val = eval(expr, env, host)?;
            let index = eval(index_expr, env, host)?;
            match (&val, &index) {
                (Value::List(items), Value::Number(n)) => {
                    // A negative index counts from the end: `xs[-1]` is the last item.
                    let i = if *n < 0.0 { items.len() as f64 + n } else { *n };
                    let out_of_range = || EvalError(format!("index {n} out of range"));
                    if i.fract() != 0.0 || i < 0.0 {
                        return Err(out_of_range());
                    }
                    items.get(i as usize).cloned().ok_or_else(out_of_range)
                }
                (Value::Record(fields), Value::Str(key)) => fields
                    .get(key)
                    .cloned()
                    .ok_or_else(|| EvalError(format!("no key '{}' in record", key))),
                _ => Err(EvalError("invalid index operation".to_string())),
            }
        }

        // A block gets its own scope, so its `let`s don't leak out.
        Expr::Block(exprs) => eval_program(exprs, &env.extend(), host),
    }
}

/// How deep rscript calls may nest before it's reported as an error. This
/// only exists to catch runaway recursion; the stack itself can't run out
/// (see `STACK_RED_ZONE`).
const MAX_CALL_DEPTH: usize = 10_000;

/// Each nested expression and each rscript call uses several (big) Rust stack
/// frames, and running out of stack aborts the whole process; Rust can't
/// catch it, and inside rshell it would kill the shell. So before evaluating
/// anything, if less than this much stack is left, `stacker` continues on a
/// fresh `STACK_SEGMENT` allocated on the heap.
const STACK_RED_ZONE: usize = 256 * 1024;
const STACK_SEGMENT: usize = 4 * 1024 * 1024;

thread_local! {
    static CALL_DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// Counts one level of call nesting while it's alive. Using `Drop` to undo
/// the count means it's undone however the call ends, including with `?`.
struct CallDepthGuard;

impl CallDepthGuard {
    fn enter() -> Result<Self, EvalError> {
        CALL_DEPTH.with(|depth| {
            if depth.get() >= MAX_CALL_DEPTH {
                return Err(EvalError(format!(
                    "too much recursion (more than {MAX_CALL_DEPTH} nested calls)"
                )));
            }
            depth.set(depth.get() + 1);
            Ok(CallDepthGuard)
        })
    }
}

impl Drop for CallDepthGuard {
    fn drop(&mut self) {
        CALL_DEPTH.with(|depth| depth.set(depth.get() - 1));
    }
}

pub fn call_function(
    func: &Value,
    args: Vec<Value>,
    host: &mut dyn Host,
) -> Result<Value, EvalError> {
    match func {
        Value::Fn { def, closure } => {
            if args.len() != def.params.len() {
                return Err(EvalError(format!(
                    "expected {} arguments, got {}",
                    def.params.len(),
                    args.len()
                )));
            }
            let _depth = CallDepthGuard::enter()?;
            let call_env = closure.extend();
            for (param, arg) in def.params.iter().zip(args) {
                call_env.set(param, arg);
            }
            eval(&def.body, &call_env, host)
        }
        Value::BuiltinFn(name) => crate::builtins::call_builtin(name, args, host),
        Value::HostFn(name) => host.call(name, args),
        _ => Err(EvalError(format!("'{}' is not a function", func))),
    }
}

/// What counts as true for `if`, `and`, `or` and `filter`: everything except
/// `false`, `nil`, `0`, and empty strings and lists.
pub fn is_truthy(val: &Value) -> bool {
    match val {
        Value::Boolean(b) => *b,
        Value::Nil => false,
        Value::Number(n) => *n != 0.0,
        Value::Str(s) => !s.is_empty(),
        Value::List(l) => !l.is_empty(),
        _ => true,
    }
}

fn eval_binary(op: &BinOp, left: &Value, right: &Value) -> Result<Value, EvalError> {
    match (op, left, right) {
        // Arithmetic
        (BinOp::Add, Value::Number(a), Value::Number(b)) => Ok(Value::Number(a + b)),
        (BinOp::Sub, Value::Number(a), Value::Number(b)) => Ok(Value::Number(a - b)),
        (BinOp::Mul, Value::Number(a), Value::Number(b)) => Ok(Value::Number(a * b)),
        (BinOp::Div, Value::Number(a), Value::Number(b)) => {
            if *b == 0.0 {
                Err(EvalError("division by zero".to_string()))
            } else {
                Ok(Value::Number(a / b))
            }
        }
        (BinOp::Mod, Value::Number(a), Value::Number(b)) => Ok(Value::Number(a % b)),

        // String concatenation with +
        (BinOp::Add, Value::Str(a), Value::Str(b)) => Ok(Value::Str(format!("{}{}", a, b))),

        // `++` joins lists and strings, and merges records (the right one's
        // fields win), so `config ++ {editor: "vim"}` is `config`, updated.
        (BinOp::Concat, Value::List(a), Value::List(b)) => {
            let mut result = a.clone();
            result.extend(b.iter().cloned());
            Ok(Value::List(result))
        }
        (BinOp::Concat, Value::Str(a), Value::Str(b)) => Ok(Value::Str(format!("{a}{b}"))),
        (BinOp::Concat, Value::Record(a), Value::Record(b)) => {
            let mut result = a.clone();
            result.extend(b.iter().map(|(k, v)| (k.clone(), v.clone())));
            Ok(Value::Record(result))
        }

        // Comparison
        (BinOp::Lt, Value::Number(a), Value::Number(b)) => Ok(Value::Boolean(a < b)),
        (BinOp::Gt, Value::Number(a), Value::Number(b)) => Ok(Value::Boolean(a > b)),
        (BinOp::Lte, Value::Number(a), Value::Number(b)) => Ok(Value::Boolean(a <= b)),
        (BinOp::Gte, Value::Number(a), Value::Number(b)) => Ok(Value::Boolean(a >= b)),

        // Equality (structural)
        (BinOp::Eq, _, _) => Ok(Value::Boolean(values_equal(left, right))),
        (BinOp::Neq, _, _) => Ok(Value::Boolean(!values_equal(left, right))),

        _ => Err(EvalError(format!(
            "cannot apply '{}' to {} and {}",
            op,
            type_name(left),
            type_name(right)
        ))),
    }
}

fn eval_unary(op: &UnaryOp, val: &Value) -> Result<Value, EvalError> {
    match (op, val) {
        (UnaryOp::Neg, Value::Number(n)) => Ok(Value::Number(-n)),
        (UnaryOp::Not, Value::Boolean(b)) => Ok(Value::Boolean(!b)),
        _ => Err(EvalError(format!(
            "cannot apply '{}' to {}",
            op,
            type_name(val)
        ))),
    }
}

pub fn values_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a == b,
        (Value::Boolean(a), Value::Boolean(b)) => a == b,
        (Value::Str(a), Value::Str(b)) => a == b,
        (Value::Nil, Value::Nil) => true,
        (Value::List(a), Value::List(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| values_equal(x, y))
        }
        (Value::Record(a), Value::Record(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, v)| b.get(k).is_some_and(|v2| values_equal(v, v2)))
        }
        _ => false,
    }
}

pub fn type_name(val: &Value) -> &'static str {
    match val {
        Value::Number(_) => "number",
        Value::Boolean(_) => "boolean",
        Value::Str(_) => "string",
        Value::List(_) => "list",
        Value::Record(_) => "record",
        Value::Fn { .. } => "function",
        Value::BuiltinFn(_) | Value::HostFn(_) => "function",
        Value::Nil => "nil",
    }
}
