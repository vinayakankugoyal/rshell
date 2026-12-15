//! Commands implemented inside the shell itself.
//!
//! Builtins write to `out`/`err` instead of printing directly, so they work
//! with pipes and redirects just like external commands.

use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use crate::{
    completion::{find_in_path, path_dirs},
    shell::{self, JobOutcome, Shell, error_message, report_stopped},
};

pub const BUILTINS: &[&str] = &[
    "cd", "echo", "exit", "fg", "history", "jobs", "path", "pwd", "source", "type",
];

pub fn is_builtin(name: &str) -> bool {
    BUILTINS.contains(&name)
}

impl Shell {
    /// Runs the builtin `argv[0]`. Usage errors go to `err`; the returned
    /// `io::Result` is for unexpected I/O failures.
    pub fn run_builtin(
        &mut self,
        argv: &[String],
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> io::Result<()> {
        let args: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
        match argv[0].as_str() {
            "cd" => cd(&args, err),
            "echo" => writeln!(out, "{}", args.join(" ")),
            "exit" => self.exit(&args, err),
            "fg" => self.fg(&args, out, err),
            "history" => self.history(&args, out, err),
            "jobs" => {
                for job in self.jobs.iter() {
                    writeln!(out, "[{}] Stopped {}", job.id, job.command)?;
                }
                Ok(())
            }
            "path" => path(&args, out, err),
            "pwd" => writeln!(out, "{}", env::current_dir()?.display()),
            "source" => match args.as_slice() {
                [file] => {
                    let result = self.source_file(Path::new(file));
                    report_file_error(err, "source", file, result)
                }
                _ => writeln!(err, "usage: source FILE"),
            },
            "type" => type_(&args, out),
            other => unreachable!("{other} is not a builtin"),
        }
    }

    /// Runs `path` as if it were typed at the prompt, including input that
    /// spans lines. Blank lines and `#` comments are skipped. The file may
    /// switch modes with `!!`, but you're back in your own mode afterwards.
    pub fn source_file(&mut self, path: &Path) -> io::Result<()> {
        let contents = fs::read_to_string(path)?;
        let mode = self.mode();
        let mut text = String::new();
        for line in contents.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            text.push_str(line);
            text.push('\n');
            if self.needs_more(&text) {
                continue;
            }
            self.run_line(&std::mem::take(&mut text));
            if self.exit_code.is_some() {
                break;
            }
        }
        // Unfinished at the end of the file: run it anyway, to get its error.
        if !text.is_empty() && self.exit_code.is_none() {
            self.run_line(&text);
        }
        self.set_mode(mode);
        Ok(())
    }

    fn exit(&mut self, args: &[&str], err: &mut dyn Write) -> io::Result<()> {
        let code = match args {
            [] => 0,
            [code] => match code.parse() {
                Ok(code) => code,
                Err(_) => {
                    writeln!(err, "exit: {code}: numeric argument required")?;
                    2
                }
            },
            _ => return writeln!(err, "exit: too many arguments"),
        };
        self.exit_code = Some(code);
        Ok(())
    }

    fn fg(&mut self, args: &[&str], out: &mut dyn Write, err: &mut dyn Write) -> io::Result<()> {
        let id = match args {
            [] => None,
            // Accept both `fg 2` and bash-style `fg %2`.
            [id] => match id.trim_start_matches('%').parse() {
                Ok(id) => Some(id),
                Err(_) => return writeln!(err, "fg: {id}: no such job"),
            },
            _ => return writeln!(err, "usage: fg [JOB]"),
        };
        if let Err(e) = self.resume_job(id, out) {
            writeln!(err, "{e}")?;
        }
        Ok(())
    }

    /// Resumes job `id` (or the most recent one) in the foreground, after
    /// writing its command to `out`. Shared by the `fg` builtin and `fg()`.
    pub fn resume_job(&mut self, id: Option<usize>, out: &mut dyn Write) -> Result<(), String> {
        let Some(mut job) = self.jobs.take(id) else {
            return Err("fg: no such job".to_string());
        };

        // Flush to show it now, not after the job finishes.
        let shown = writeln!(out, "{}", job.command).and_then(|()| out.flush());
        if let Err(e) = shown {
            self.jobs.restore(job);
            return Err(format!("fg: {}", error_message(&e)));
        }

        match shell::resume(&job) {
            Ok(JobOutcome::Stopped(pids)) => {
                job.pids = pids;
                report_stopped(job.id, &job.command);
                self.jobs.restore(job);
                Ok(())
            }
            Ok(_) => Ok(()),
            // E.g. the job was killed by something else while stopped.
            Err(e) => Err(format!("fg: {}", error_message(&e))),
        }
    }

    fn history(
        &mut self,
        args: &[&str],
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> io::Result<()> {
        let history = &mut self.history;
        match args {
            [] => history.show(None, out),
            ["-r", file] => report_file_error(err, "history", file, history.read_from(file)),
            ["-w", file] => report_file_error(err, "history", file, history.write_to(file)),
            ["-a", file] => report_file_error(err, "history", file, history.append_to(file)),
            [n] => match n.parse() {
                Ok(n) => history.show(Some(n), out),
                Err(_) => writeln!(err, "history: {n}: numeric argument required"),
            },
            _ => writeln!(err, "usage: history [N] | history (-r|-w|-a) FILE"),
        }
    }
}

fn cd(args: &[&str], err: &mut dyn Write) -> io::Result<()> {
    let result = match args {
        [] => change_dir(None),
        [dir] => change_dir(Some(dir)),
        _ => Err("cd: too many arguments".to_string()),
    };
    if let Err(e) = result {
        writeln!(err, "{e}")?;
    }
    Ok(())
}

/// Changes to `dir`, or to `$HOME` if `None`. Shared by `cd` and `cd()`.
pub fn change_dir(dir: Option<&str>) -> Result<(), String> {
    let target = match dir {
        Some(dir) => dir.to_string(),
        None => env::var("HOME").map_err(|_| "cd: HOME not set".to_string())?,
    };
    env::set_current_dir(&target).map_err(|e| format!("cd: {target}: {}", error_message(&e)))
}

fn type_(args: &[&str], out: &mut dyn Write) -> io::Result<()> {
    for name in args {
        if is_builtin(name) {
            writeln!(out, "{name} is a shell builtin")?;
        } else if let Some(path) = find_in_path(name) {
            writeln!(out, "{name} is {}", path.display())?;
        } else {
            writeln!(out, "{name}: not found")?;
        }
    }
    Ok(())
}

/// `path` shows `$PATH`; `path -a DIR...` appends, `-p DIR...` prepends, `-r DIR...` removes.
fn path(args: &[&str], out: &mut dyn Write, err: &mut dyn Write) -> io::Result<()> {
    let mut dirs = path_dirs();
    let is_one_of = |dirs: &[&str], d: &PathBuf| dirs.iter().any(|x| d == Path::new(x));

    match args {
        [] => {
            for dir in &dirs {
                writeln!(out, "{}", dir.display())?;
            }
            return Ok(());
        }
        ["-a", new @ ..] if !new.is_empty() => {
            for dir in new.iter().map(PathBuf::from) {
                if !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        }
        ["-p", new @ ..] if !new.is_empty() => {
            dirs.retain(|d| !is_one_of(new, d));
            dirs.splice(0..0, new.iter().map(PathBuf::from));
        }
        ["-r", old @ ..] if !old.is_empty() => dirs.retain(|d| !is_one_of(old, d)),
        _ => return writeln!(err, "usage: path [(-a|-p|-r) DIR...]"),
    }

    match env::join_paths(dirs) {
        // SAFETY: `set_var` is unsafe because another thread reading the
        // environment at the same moment is undefined behavior. The only other
        // threads we start just write to a pipe and never touch the environment.
        Ok(new_path) => unsafe { env::set_var("PATH", new_path) },
        Err(e) => writeln!(err, "path: {e}")?,
    }
    Ok(())
}

/// Prints `cmd: file: reason` if `result` failed.
fn report_file_error(
    err: &mut dyn Write,
    cmd: &str,
    file: &str,
    result: io::Result<()>,
) -> io::Result<()> {
    if let Err(e) = result {
        writeln!(err, "{cmd}: {file}: {}", error_message(&e))?;
    }
    Ok(())
}
