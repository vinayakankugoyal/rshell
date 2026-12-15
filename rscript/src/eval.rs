use std::collections::HashMap;
use std::fmt;

use crate::ast::{BinOp, Expr, UnaryOp};
use crate::env::Env;
use crate::value::Value;

#[derive(Debug)]
pub struct EvalError(pub String);

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

pub fn eval(expr: &Expr, env: &mut Env) -> Result<Value, EvalError> {
    match expr {
        Expr::Number(n) => Ok(Value::Number(*n)),
        Expr::Boolean(b) => Ok(Value::Boolean(*b)),
        Expr::Str(s) => Ok(Value::Str(s.clone())),

        Expr::List(items) => {
            let values: Result<Vec<Value>, _> =
                items.iter().map(|item| eval(item, env)).collect();
            Ok(Value::List(values?))
        }

        Expr::Record(fields) => {
            let values: Result<HashMap<String, Value>, _> = fields
                .iter()
                .map(|(name, expr)| Ok((name.clone(), eval(expr, env)?)))
                .collect();
            Ok(Value::Record(values?))
        }

        Expr::Ident(name) => env
            .get(name)
            .cloned()
            .ok_or_else(|| EvalError(format!("undefined variable: {}", name))),

        Expr::Let(name, value_expr) => {
            let mut value = eval(value_expr, env)?;
            // If the value is a function definition then we 
            // tell the function its new name, so that later
            // we can do recusrion properly.
            if let Value::Fn { name: ref mut fn_name, .. } = value {
                *fn_name = Some(name.clone());
            }
            env.set(name.clone(), value);
            Ok(Value::Nil)
        }

        Expr::Fn(params, body) => Ok(Value::Fn {
            name: None,
            params: params.clone(),
            body: *body.clone(),
            closure: env.clone(),
        }),

        Expr::Call(func_expr, arg_exprs) => {
            let func = eval(func_expr, env)?;
            let args: Result<Vec<Value>, _> =
                arg_exprs.iter().map(|arg| eval(arg, env)).collect();
            let args = args?;
            call_function(&func, args)
        }

        Expr::Binary(left, op, right) => {
            // Short-circuit for and/or
            if matches!(op, BinOp::And) {
                let left_val = eval(left, env)?;
                return if is_truthy(&left_val) {
                    eval(right, env)
                } else {
                    Ok(left_val)
                };
            }
            if matches!(op, BinOp::Or) {
                let left_val = eval(left, env)?;
                return if is_truthy(&left_val) {
                    Ok(left_val)
                } else {
                    eval(right, env)
                };
            }

            let left_val = eval(left, env)?;
            let right_val = eval(right, env)?;
            eval_binary(op, &left_val, &right_val)
        }

        Expr::Unary(op, expr) => {
            let val = eval(expr, env)?;
            eval_unary(op, &val)
        }

        Expr::If(cond, then_expr, else_expr) => {
            let cond_val = eval(cond, env)?;
            if is_truthy(&cond_val) {
                eval(then_expr, env)
            } else {
                eval(else_expr, env)
            }
        }

        Expr::FieldAccess(expr, field) => {
            let val = eval(expr, env)?;
            match val {
                Value::Record(fields) => fields
                    .get(field)
                    .cloned()
                    .ok_or_else(|| EvalError(format!("no field '{}' in record", field))),
                _ => Err(EvalError("field access on non-record".to_string())),
            }
        }

        Expr::Index(expr, index_expr) => {
            let val = eval(expr, env)?;
            let index = eval(index_expr, env)?;
            match (&val, &index) {
                (Value::List(items), Value::Number(n)) => {
                    let i = *n as usize;
                    items
                        .get(i)
                        .cloned()
                        .ok_or_else(|| EvalError(format!("index {} out of bounds", i)))
                }
                (Value::Record(fields), Value::Str(key)) => fields
                    .get(key)
                    .cloned()
                    .ok_or_else(|| EvalError(format!("no key '{}' in record", key))),
                _ => Err(EvalError("invalid index operation".to_string())),
            }
        }

        Expr::Block(exprs) => {
            let mut result = Value::Nil;
            for expr in exprs {
                result = eval(expr, env)?;
            }
            Ok(result)
        }
    }
}

pub fn call_function(func: &Value, args: Vec<Value>) -> Result<Value, EvalError> {
    match func {
        Value::Fn {
            name,
            params,
            body,
            closure,
        } => {
            if args.len() != params.len() {
                return Err(EvalError(format!(
                    "expected {} arguments, got {}",
                    params.len(),
                    args.len()
                )));
            }
            let mut call_env = closure.extend();
            // This is needed for recursion so that a function can
            // call itself.
            if let Some(fn_name) = name {
                call_env.set(fn_name.clone(), func.clone());
            }
            for (param, arg) in params.iter().zip(args.iter()) {
                call_env.set(param.clone(), arg.clone());
            }
            eval(body, &mut call_env)
        }
        Value::BuiltinFn(name) => crate::builtins::call_builtin(name, args),
        _ => Err(EvalError(format!("'{}' is not a function", func))),
    }
}

fn is_truthy(val: &Value) -> bool {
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
        (BinOp::Add, Value::Str(a), Value::Str(b)) => {
            Ok(Value::Str(format!("{}{}", a, b)))
        }

        // List concatenation with ++
        (BinOp::Concat, Value::List(a), Value::List(b)) => {
            let mut result = a.clone();
            result.extend(b.iter().cloned());
            Ok(Value::List(result))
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

fn values_equal(a: &Value, b: &Value) -> bool {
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
        Value::BuiltinFn(_) => "function",
        Value::Nil => "nil",
    }
}
