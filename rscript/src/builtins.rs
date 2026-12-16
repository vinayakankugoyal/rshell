use std::io::{self, Write};
use std::process::Command;

use crate::env::Env;
use crate::eval::{EvalError, call_function, is_truthy, type_name, values_equal};
use crate::value::{Fields, Value};
use crate::{Doc, Host};

/// The most numbers `range` makes at once (about 60 MB of values).
const MAX_RANGE: i64 = 1_000_000;

/// Every builtin function, and what `help()` says about it.
pub const BUILTINS: &[Doc] = &[
    Doc::new("print", "print(value)", "Print a value, without a newline"),
    Doc::new("println", "println(value)", "Print a value and a newline"),
    Doc::new(
        "input",
        "input() or input(prompt)",
        "Read a line typed by the user",
    ),
    Doc::new("len", "len(value)", "Length of a list, string or record"),
    Doc::new("head", "head(list)", "The first item of a list"),
    Doc::new("tail", "tail(list)", "Every item but the first"),
    Doc::new(
        "push",
        "push(list, item)",
        "A copy of the list with item at the end",
    ),
    Doc::new("map", "map(list, f)", "A list of f(item) for each item"),
    Doc::new(
        "each",
        "each(list, f)",
        "Call f(item) for each item, like print",
    ),
    Doc::new(
        "filter",
        "filter(list, f)",
        "The items where f(item) is true",
    ),
    Doc::new(
        "reduce",
        "reduce(list, init, f)",
        "Combine items: f(f(init, a), b), ...",
    ),
    Doc::new("keys", "keys(record)", "A record's field names, in order"),
    Doc::new("values", "values(record)", "A record's values, in order"),
    Doc::new("has", "has(record, name)", "Whether a record has a field"),
    Doc::new("lines", "lines(string)", "Split a string into its lines"),
    Doc::new(
        "split",
        "split(string, separator)",
        "Split a string at each separator",
    ),
    Doc::new(
        "join",
        "join(list, separator)",
        "Join items into one string",
    ),
    Doc::new("trim", "trim(string)", "Remove whitespace from both ends"),
    Doc::new(
        "contains",
        "contains(string_or_list, x)",
        "Whether x is a substring or an item",
    ),
    Doc::new(
        "starts_with",
        "starts_with(string, prefix)",
        "Whether a string starts with prefix",
    ),
    Doc::new(
        "ends_with",
        "ends_with(string, suffix)",
        "Whether a string ends with suffix",
    ),
    Doc::new(
        "replace",
        "replace(string, from, to)",
        "Replace every from with to",
    ),
    Doc::new(
        "range",
        "range(end) or range(start, end)",
        "Numbers from start (or 0) to end - 1",
    ),
    Doc::new(
        "type_of",
        "type_of(value)",
        "A value's type, like \"number\"",
    ),
    Doc::new(
        "to_string",
        "to_string(value)",
        "A value as a string, as it prints",
    ),
    Doc::new(
        "to_number",
        "to_number(value)",
        "Parse a string (or bool) as a number",
    ),
    Doc::new(
        "exec",
        "exec(program, args...)",
        "Run a program, return its output",
    ),
    Doc::new(
        "help",
        "help() or help(name)",
        "What each function does, or just one",
    ),
];

/// Register all builtin functions into the given environment.
pub fn register(env: &Env) {
    for builtin in BUILTINS {
        env.set(builtin.name, Value::BuiltinFn(builtin.name.to_string()));
    }
}

/// Dispatch a builtin call by name.
pub fn call_builtin(name: &str, args: Vec<Value>, host: &mut dyn Host) -> Result<Value, EvalError> {
    match name {
        "help" => {
            // The builtins and the host's functions, alphabetically.
            let mut docs: Vec<Doc> = BUILTINS.iter().chain(host.docs()).copied().collect();
            docs.sort_by_key(|doc| doc.name);
            match args.as_slice() {
                [] => Ok(Value::List(docs.iter().map(doc_record).collect())),
                // `help("map")`, or `help(map)` with the function itself.
                [Value::Str(wanted) | Value::BuiltinFn(wanted) | Value::HostFn(wanted)] => docs
                    .iter()
                    .find(|doc| doc.name == wanted)
                    .map(doc_record)
                    .ok_or_else(|| EvalError(format!("help: no function named {wanted}"))),
                _ => Err(usage(name)),
            }
        }
        // I/O
        "print" => {
            check_arity(name, &args, 1)?;
            print!("{}", args[0]);
            io::stdout().flush().ok();
            Ok(Value::Nil)
        }
        "println" => {
            check_arity(name, &args, 1)?;
            println!("{}", args[0]);
            Ok(Value::Nil)
        }
        "input" => {
            if args.len() == 1 {
                print!("{}", args[0]);
                io::stdout().flush().ok();
            }
            let mut line = String::new();
            io::stdin()
                .read_line(&mut line)
                .map_err(|e| EvalError(format!("input error: {}", e)))?;
            Ok(Value::Str(line.trim_end_matches('\n').to_string()))
        }

        // List operations
        "len" => {
            check_arity(name, &args, 1)?;
            match &args[0] {
                Value::List(items) => Ok(Value::Number(items.len() as f64)),
                // Characters, not bytes: `len("café")` is 4.
                Value::Str(s) => Ok(Value::Number(s.chars().count() as f64)),
                Value::Record(fields) => Ok(Value::Number(fields.len() as f64)),
                _ => Err(EvalError(format!(
                    "len: expected list, string, or record, got {}",
                    type_name(&args[0])
                ))),
            }
        }
        "head" => {
            check_arity(name, &args, 1)?;
            match &args[0] {
                Value::List(items) => items
                    .first()
                    .cloned()
                    .ok_or_else(|| EvalError("head: empty list".to_string())),
                _ => Err(EvalError("head: expected list".to_string())),
            }
        }
        "tail" => {
            check_arity(name, &args, 1)?;
            match &args[0] {
                Value::List(items) => {
                    if items.is_empty() {
                        Err(EvalError("tail: empty list".to_string()))
                    } else {
                        Ok(Value::List(items[1..].to_vec()))
                    }
                }
                _ => Err(EvalError("tail: expected list".to_string())),
            }
        }
        "push" => {
            check_arity(name, &args, 2)?;
            match &args[0] {
                Value::List(items) => {
                    let mut new_list = items.clone();
                    new_list.push(args[1].clone());
                    Ok(Value::List(new_list))
                }
                _ => Err(EvalError(
                    "push: expected list as first argument".to_string(),
                )),
            }
        }
        // Like `map`, but for what `f` does rather than what it returns (like
        // printing), so there's no list of results to show.
        "each" => match args.as_slice() {
            [Value::List(items), func] => {
                for item in items {
                    call_function(func, vec![item.clone()], host)?;
                }
                Ok(Value::Nil)
            }
            _ => Err(usage(name)),
        },
        "map" => {
            check_arity(name, &args, 2)?;
            match &args[0] {
                Value::List(items) => {
                    let func = &args[1];
                    let results: Result<Vec<Value>, _> = items
                        .iter()
                        .map(|item| call_function(func, vec![item.clone()], host))
                        .collect();
                    Ok(Value::List(results?))
                }
                _ => Err(EvalError(
                    "map: expected list as first argument".to_string(),
                )),
            }
        }
        "filter" => {
            check_arity(name, &args, 2)?;
            match &args[0] {
                Value::List(items) => {
                    let func = &args[1];
                    let mut results = Vec::new();
                    for item in items {
                        let keep = call_function(func, vec![item.clone()], host)?;
                        if is_truthy(&keep) {
                            results.push(item.clone());
                        }
                    }
                    Ok(Value::List(results))
                }
                _ => Err(EvalError(
                    "filter: expected list as first argument".to_string(),
                )),
            }
        }
        "reduce" => {
            check_arity(name, &args, 3)?;
            match &args[0] {
                Value::List(items) => {
                    let init = &args[1];
                    let func = &args[2];
                    let mut acc = init.clone();
                    for item in items {
                        acc = call_function(func, vec![acc, item.clone()], host)?;
                    }
                    Ok(acc)
                }
                _ => Err(EvalError(
                    "reduce: expected list as first argument".to_string(),
                )),
            }
        }

        // Record operations
        "keys" => {
            check_arity(name, &args, 1)?;
            match &args[0] {
                Value::Record(fields) => Ok(Value::List(
                    fields.keys().map(|k| Value::Str(k.clone())).collect(),
                )),
                _ => Err(EvalError("keys: expected record".to_string())),
            }
        }
        "values" => {
            check_arity(name, &args, 1)?;
            match &args[0] {
                Value::Record(fields) => Ok(Value::List(fields.values().cloned().collect())),
                _ => Err(EvalError("values: expected record".to_string())),
            }
        }
        "has" => {
            check_arity(name, &args, 2)?;
            match (&args[0], &args[1]) {
                (Value::Record(fields), Value::Str(key)) => {
                    Ok(Value::Boolean(fields.contains_key(key)))
                }
                _ => Err(EvalError("has: expected record and string".to_string())),
            }
        }

        // Type helpers
        "type_of" => {
            check_arity(name, &args, 1)?;
            Ok(Value::Str(type_name(&args[0]).to_string()))
        }
        "lines" => {
            check_arity(name, &args, 1)?;
            match &args[0] {
                Value::Str(s) => Ok(Value::List(
                    s.lines().map(|line| Value::Str(line.to_string())).collect(),
                )),
                _ => Err(EvalError("lines: expected string".to_string())),
            }
        }
        "to_string" => {
            check_arity(name, &args, 1)?;
            Ok(Value::Str(format!("{}", args[0])))
        }
        "to_number" => {
            check_arity(name, &args, 1)?;
            match &args[0] {
                Value::Number(n) => Ok(Value::Number(*n)),
                Value::Str(s) => s
                    .parse::<f64>()
                    .map(Value::Number)
                    .map_err(|_| EvalError(format!("to_number: cannot parse '{}'", s))),
                Value::Boolean(b) => Ok(Value::Number(if *b { 1.0 } else { 0.0 })),
                _ => Err(EvalError(format!(
                    "to_number: cannot convert {}",
                    type_name(&args[0])
                ))),
            }
        }

        // Strings. Each matches its arguments' shape; anything else falls
        // through to a usage error.
        "split" => match args.as_slice() {
            [Value::Str(s), Value::Str(sep)] if !sep.is_empty() => {
                Ok(strings(s.split(sep.as_str())))
            }
            _ => Err(usage(name)),
        },
        "join" => match args.as_slice() {
            [Value::List(items), Value::Str(sep)] => {
                // Strings as they are, anything else as it prints.
                let parts: Vec<String> = items
                    .iter()
                    .map(|item| match item {
                        Value::Str(s) => s.clone(),
                        other => other.to_string(),
                    })
                    .collect();
                Ok(Value::Str(parts.join(sep)))
            }
            _ => Err(usage(name)),
        },
        "trim" => match args.as_slice() {
            [Value::Str(s)] => Ok(Value::Str(s.trim().to_string())),
            _ => Err(usage(name)),
        },
        "contains" => match args.as_slice() {
            [Value::Str(s), Value::Str(part)] => Ok(Value::Boolean(s.contains(part.as_str()))),
            [Value::List(items), item] => {
                Ok(Value::Boolean(items.iter().any(|x| values_equal(x, item))))
            }
            _ => Err(usage(name)),
        },
        "starts_with" => match args.as_slice() {
            [Value::Str(s), Value::Str(prefix)] => {
                Ok(Value::Boolean(s.starts_with(prefix.as_str())))
            }
            _ => Err(usage(name)),
        },
        "ends_with" => match args.as_slice() {
            [Value::Str(s), Value::Str(suffix)] => Ok(Value::Boolean(s.ends_with(suffix.as_str()))),
            _ => Err(usage(name)),
        },
        "replace" => match args.as_slice() {
            [Value::Str(s), Value::Str(from), Value::Str(to)] if !from.is_empty() => {
                Ok(Value::Str(s.replace(from.as_str(), to)))
            }
            _ => Err(usage(name)),
        },

        // `range(3)` is `[0, 1, 2]`; `range(2, 5)` is `[2, 3, 4]`.
        "range" => {
            let (start, end) = match args.as_slice() {
                [Value::Number(end)] => (0.0, *end),
                [Value::Number(start), Value::Number(end)] => (*start, *end),
                _ => return Err(usage(name)),
            };
            let (start, end) = (start.ceil() as i64, end.ceil() as i64);
            // `range(10000000000)` would need hundreds of gigabytes, and
            // running out of memory aborts the process (and rshell with it).
            if end.saturating_sub(start) > MAX_RANGE {
                return Err(EvalError(format!(
                    "range: too many numbers (at most {MAX_RANGE})"
                )));
            }
            Ok(Value::List(
                (start..end).map(|n| Value::Number(n as f64)).collect(),
            ))
        }

        // Shell interop
        "exec" => {
            if args.is_empty() {
                return Err(EvalError("exec: expected at least 1 argument".to_string()));
            }
            let cmd = match &args[0] {
                Value::Str(s) => s.clone(),
                _ => return Err(EvalError("exec: command must be a string".to_string())),
            };
            let cmd_args: Vec<String> = args[1..].iter().map(|a| format!("{}", a)).collect();
            let output = Command::new(&cmd)
                .args(&cmd_args)
                .output()
                .map_err(|e| EvalError(format!("exec: {}", e)))?;
            let stdout = String::from_utf8_lossy(&output.stdout);
            Ok(Value::Str(stdout.trim_end_matches('\n').to_string()))
        }

        _ => Err(EvalError(format!("unknown builtin: {}", name))),
    }
}

fn check_arity(name: &str, args: &[Value], expected: usize) -> Result<(), EvalError> {
    if args.len() != expected {
        Err(EvalError(format!(
            "{}: expected {} argument(s), got {}",
            name,
            expected,
            args.len()
        )))
    } else {
        Ok(())
    }
}

/// The error for calling builtin `name` wrongly: how to call it.
fn usage(name: &str) -> EvalError {
    match BUILTINS.iter().find(|doc| doc.name == name) {
        Some(doc) => EvalError(format!("usage: {}", doc.usage)),
        None => EvalError(format!("{name}: called wrongly")),
    }
}

/// `{name, usage, description}`, as `help` shows it.
fn doc_record(doc: &Doc) -> Value {
    let fields: Fields = [
        ("name", doc.name),
        ("usage", doc.usage),
        ("description", doc.description),
    ]
    .into_iter()
    .map(|(field, text)| (field.to_string(), Value::Str(text.to_string())))
    .collect();
    Value::Record(fields)
}

fn strings<'a>(items: impl Iterator<Item = &'a str>) -> Value {
    Value::List(items.map(|s| Value::Str(s.to_string())).collect())
}
