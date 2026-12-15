//! The shell's features as rscript functions, for script mode: `cd("src")`,
//! `history(10)`, `jobs()`, ...
//!
//! Unlike builtins, which print text, these return values you can keep
//! working with: `filter(history(), fn(line) -> line != "ls")`.

use std::{collections::HashMap, env, io, path::Path};

use rscript::{Env, EvalError, Host, Value};

use crate::{
    builtins::change_dir,
    completion::find_in_path,
    shell::{Shell, error_message},
};

/// Each function, and how to call it (shown when it's called wrongly).
const FUNCTIONS: &[(&str, &str)] = &[
    ("cd", "cd() or cd(dir)"),
    ("cwd", "cwd()"),
    ("exit", "exit() or exit(code)"),
    ("fg", "fg() or fg(job_id)"),
    ("history", "history() or history(count)"),
    ("jobs", "jobs()"),
    ("source", "source(file)"),
    ("which", "which(program)"),
];

/// Defines the functions in rscript's global scope.
pub fn register(env: &Env) {
    for (name, _) in FUNCTIONS {
        env.set(*name, Value::HostFn(name.to_string()));
    }
}

impl Host for Shell {
    fn call(&mut self, name: &str, args: Vec<Value>) -> Result<Value, EvalError> {
        use Value::{Number, Str};

        // Each arm matches a name *and* the shape of its arguments, so wrong
        // calls fall through to the usage error at the bottom.
        let result = match (name, args.as_slice()) {
            ("cd", []) => change_dir(None).and_then(|()| cwd()),
            ("cd", [Str(dir)]) => change_dir(Some(dir)).and_then(|()| cwd()),

            ("cwd", []) => cwd(),

            ("exit", []) => {
                self.exit_code = Some(0);
                Ok(Value::Nil)
            }
            ("exit", [Number(code)]) => {
                self.exit_code = Some(*code as i32);
                Ok(Value::Nil)
            }

            ("fg", []) => self
                .resume_job(None, &mut io::stdout())
                .map(|()| Value::Nil),
            ("fg", [Number(id)]) => self
                .resume_job(Some(*id as usize), &mut io::stdout())
                .map(|()| Value::Nil),

            ("history", []) => Ok(strings(self.history.entries())),
            ("history", [Number(count)]) => {
                let entries = self.history.entries();
                let start = entries.len().saturating_sub(*count as usize);
                Ok(strings(&entries[start..]))
            }

            ("jobs", []) => Ok(Value::List(
                self.jobs
                    .iter()
                    .map(|job| {
                        record([
                            ("id", Number(job.id as f64)),
                            ("command", Str(job.command.clone())),
                        ])
                    })
                    .collect(),
            )),

            ("source", [Str(file)]) => self
                .source_file(Path::new(file))
                .map(|()| Value::Nil)
                .map_err(|e| format!("source: {file}: {}", error_message(&e))),

            ("which", [Str(program)]) => Ok(
                find_in_path(program).map_or(Value::Nil, |path| Str(path.display().to_string()))
            ),

            _ => {
                let usage = FUNCTIONS.iter().find(|(n, _)| *n == name);
                Err(match usage {
                    Some((_, usage)) => format!("usage: {usage}"),
                    None => format!("{name}: no such function"),
                })
            }
        };
        result.map_err(EvalError)
    }
}

fn cwd() -> Result<Value, String> {
    env::current_dir()
        .map(|dir| Value::Str(dir.display().to_string()))
        .map_err(|e| format!("cwd: {}", error_message(&e)))
}

fn strings(items: &[String]) -> Value {
    Value::List(items.iter().cloned().map(Value::Str).collect())
}

fn record<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Record(
        fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect::<HashMap<_, _>>(),
    )
}
