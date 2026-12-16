//! The shell's features as rscript functions, for script mode: `cd("src")`,
//! `history(10)`, `jobs()`, ...
//!
//! Unlike builtins, which print text, these return values you can keep
//! working with: `filter(history(), fn(line) -> line != "ls")`.

use std::{env, fs, io, path::Path};

use rscript::{Doc, Env, EvalError, Host, Value};

use crate::{
    builtins::change_dir,
    completion::find_in_path,
    shell::{Shell, error_message},
};

/// Each function: how to call it (shown when it's called wrongly) and what
/// it does (shown by `help()`).
pub const FUNCTIONS: &[Doc] = &[
    Doc::new(
        "cd",
        "cd() or cd(dir)",
        "Change directory (home if none given)",
    ),
    Doc::new("cwd", "cwd()", "The current directory"),
    Doc::new(
        "exit",
        "exit() or exit(code)",
        "Exit rshell (status 0 if none given)",
    ),
    Doc::new(
        "fg",
        "fg() or fg(job_id)",
        "Resume a stopped job (latest if none)",
    ),
    Doc::new(
        "files",
        "files() or files(dir)",
        "Records for each file in dir (or .)",
    ),
    Doc::new(
        "history",
        "history() or history(count)",
        "History lines, or the last count",
    ),
    Doc::new("jobs", "jobs()", "Stopped jobs, as {id, command} records"),
    Doc::new(
        "sh",
        "sh(command_line)",
        "Run a command, capture out/err/status",
    ),
    Doc::new(
        "source",
        "source(file)",
        "Run a file as if typed at the prompt",
    ),
    Doc::new(
        "which",
        "which(program)",
        "Where a program is on PATH, or nil",
    ),
];

/// Defines the functions in rscript's global scope.
pub fn register(env: &Env) {
    for function in FUNCTIONS {
        env.set(function.name, Value::HostFn(function.name.to_string()));
    }
}

impl Host for Shell {
    fn call(&mut self, name: &str, args: Vec<Value>) -> Result<Value, EvalError> {
        use Value::{Number, Str};

        // Changes to `env` earlier in the same line must be in place before
        // anything (like `sh`) starts a process.
        self.store_env().map_err(EvalError)?;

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

            ("files", []) => files("."),
            ("files", [Str(dir)]) => files(dir),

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

            ("sh", [Str(line)]) => self
                .capture(line)
                .map(|c| {
                    record([
                        ("ok", Value::Boolean(c.status == 0)),
                        ("status", Number(c.status.into())),
                        ("out", Str(c.out)),
                        ("err", Str(c.err)),
                    ])
                })
                .map_err(|e| format!("sh: {e}")),

            ("source", [Str(file)]) => self
                .source_file(Path::new(file))
                .map(|()| Value::Nil)
                .map_err(|e| format!("source: {file}: {}", error_message(&e))),

            ("which", [Str(program)]) => Ok(
                find_in_path(program).map_or(Value::Nil, |path| Str(path.display().to_string()))
            ),

            _ => {
                let function = FUNCTIONS.iter().find(|f| f.name == name);
                Err(match function {
                    Some(function) => format!("usage: {}", function.usage),
                    None => format!("{name}: no such function"),
                })
            }
        };
        result.map_err(EvalError)
    }

    fn docs(&self) -> &[Doc] {
        FUNCTIONS
    }
}

fn cwd() -> Result<Value, String> {
    env::current_dir()
        .map(|dir| Value::Str(dir.display().to_string()))
        .map_err(|e| format!("cwd: {}", error_message(&e)))
}

/// The entries of `dir`, sorted by name, as records:
/// `{name, kind: "file"|"dir"|"link"|"other", size, ext, hidden, path}`.
fn files(dir: &str) -> Result<Value, String> {
    let error = |e: io::Error| format!("files: {dir}: {}", error_message(&e));
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).map_err(error)? {
        let entry = entry.map_err(error)?;
        // `file_type` and `metadata` don't follow symlinks, so a link is a
        // "link", not whatever it points to.
        let file_type = entry.file_type().map_err(error)?;
        let size = entry.metadata().map_err(error)?.len();
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = match dir {
            "." => name.clone(),
            _ => Path::new(dir).join(&name).display().to_string(),
        };
        let kind = if file_type.is_symlink() {
            "link"
        } else if file_type.is_dir() {
            "dir"
        } else if file_type.is_file() {
            "file"
        } else {
            "other"
        };
        let ext = Path::new(&name)
            .extension()
            .map_or(String::new(), |ext| ext.to_string_lossy().into_owned());
        let sort_key = name.clone();
        let hidden = name.starts_with('.');
        // Fields keep this order, so it's also the order of a table's columns.
        let file = record([
            ("name", Value::Str(name)),
            ("kind", Value::Str(kind.to_string())),
            ("size", Value::Number(size as f64)),
            ("ext", Value::Str(ext)),
            ("hidden", Value::Boolean(hidden)),
            ("path", Value::Str(path)),
        ]);
        files.push((sort_key, file));
    }
    // `read_dir` returns entries in no particular order.
    files.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(Value::List(
        files.into_iter().map(|(_, file)| file).collect(),
    ))
}

fn strings(items: &[String]) -> Value {
    Value::List(items.iter().cloned().map(Value::Str).collect())
}

fn record<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Record(
        fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect::<rscript::Fields>(),
    )
}
