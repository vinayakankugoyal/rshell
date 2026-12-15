//! Executes parsed pipelines: spawning processes, wiring up pipes and
//! redirects, and waiting for (or suspending) foreground jobs.

use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, Write},
    mem,
    os::unix::process::CommandExt,
    process::{Child, ChildStdout, Command, Stdio},
    thread,
};

use nix::{
    errno::Errno,
    sys::{
        signal::{self, SigHandler, Signal, killpg},
        wait::{WaitPidFlag, WaitStatus, waitpid},
    },
    unistd::{Pid, getpgrp, tcsetpgrp},
};

use crate::{
    builtins, functions,
    history::History,
    jobs::{Job, Jobs},
    parser::{self, Redirect, SimpleCommand, Var},
};
use rscript::Value;

/// Signals the shell ignores:
/// - SIGINT, SIGQUIT, SIGTSTP (Ctrl+C, Ctrl+\, Ctrl+Z) should only affect the
///   running command, not the shell.
/// - SIGTTOU/SIGTTIN are sent to background process groups that touch the
///   terminal. The shell is "in the background" while a job runs, and must
///   still be able to take the terminal back afterwards.
const SHELL_IGNORED_SIGNALS: [Signal; 5] = [
    Signal::SIGINT,
    Signal::SIGQUIT,
    Signal::SIGTSTP,
    Signal::SIGTTIN,
    Signal::SIGTTOU,
];

pub fn ignore_job_control_signals() -> nix::Result<()> {
    for sig in SHELL_IGNORED_SIGNALS {
        // SAFETY: `SigIgn` doesn't install any handler code, so nothing can run
        // in signal context.
        unsafe { signal::signal(sig, SigHandler::SigIgn) }?;
    }
    Ok(())
}

/// Runs in the child between `fork` and `exec`. Ignored signals stay ignored
/// across `exec`, so without this, Ctrl+C couldn't stop child processes either.
fn restore_default_signals() -> io::Result<()> {
    for sig in SHELL_IGNORED_SIGNALS {
        // SAFETY: `signal` is async-signal-safe, which is what `pre_exec` requires.
        unsafe { signal::signal(sig, SigHandler::SigDfl) }?;
    }
    Ok(())
}

/// How a line without a `!!` prefix is run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// As rscript (the default).
    Script,
    /// As a traditional shell command line. Toggled with a bare `!!`.
    Command,
}

impl Mode {
    fn toggled(self) -> Self {
        match self {
            Mode::Script => Mode::Command,
            Mode::Command => Mode::Script,
        }
    }
}

/// Marks a line as a command, whatever the mode. Lines typed in command mode
/// are saved to history with it, so recalling them in script mode still works.
const COMMAND_PREFIX: &str = "!!";

pub struct Shell {
    pub history: History,
    pub jobs: Jobs,
    /// Set by the `exit` builtin; the main loop stops once this is `Some`.
    pub exit_code: Option<i32>,
    mode: Mode,
    /// rscript's global scope: `let`s at the prompt live here.
    script: rscript::Env,
}

/// Where the next command in a pipeline reads its stdin from.
enum Input {
    /// Inherit the shell's stdin (the terminal).
    Terminal,
    /// The stdout of the previous external command.
    Pipe(ChildStdout),
    /// Output already produced by a builtin.
    Bytes(Vec<u8>),
}

pub enum JobOutcome {
    Finished,
    /// Killed by Ctrl+C.
    Interrupted,
    /// Suspended by Ctrl+Z. Holds the processes that haven't exited yet.
    Stopped(Vec<Pid>),
}

impl Shell {
    pub fn new() -> Self {
        let script = rscript::global_env();
        functions::register(&script);
        Self {
            history: History::new(),
            jobs: Jobs::new(),
            exit_code: None,
            mode: Mode::Script,
            script,
        }
    }

    /// Runs rscript source with this shell providing the host functions.
    fn eval(&mut self, source: &str) -> Result<Value, rscript::Error> {
        // `self` is lent to rscript as the host, so it can't also lend out
        // `self.script`. Cloning the `Env` is just another handle to it.
        let env = self.script.clone();
        rscript::run_with(source, &env, self)
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        // In command mode, browse only command lines, shown without the prefix.
        self.history
            .set_view((mode == Mode::Command).then(|| format!("{COMMAND_PREFIX} ")));
    }

    /// How `line` is saved to history: what it would take to run it the same
    /// way from either mode. `None` for lines not worth saving.
    pub fn history_entry(&self, line: &str) -> Option<String> {
        let line = line.trim();
        if line.is_empty() || line == COMMAND_PREFIX {
            None
        } else if self.mode == Mode::Command && !line.starts_with(COMMAND_PREFIX) {
            Some(format!("{COMMAND_PREFIX} {line}"))
        } else {
            Some(line.to_string())
        }
    }

    /// Runs one line of input:
    /// - `!!` on its own switches between script and command mode
    /// - `!! cmd` runs `cmd` as a command in either mode
    /// - anything else runs as rscript or as a command, depending on the mode
    pub fn run_line(&mut self, line: &str) {
        let line = line.trim();
        if line == COMMAND_PREFIX {
            self.set_mode(self.mode.toggled());
        } else if let Some(command) = line.strip_prefix(COMMAND_PREFIX) {
            self.run_command(command);
        } else {
            match self.mode {
                Mode::Script => self.run_script(line),
                Mode::Command => self.run_command(line),
            }
        }
    }

    fn run_script(&mut self, source: &str) {
        match self.eval(source) {
            Ok(Value::Nil) => {}
            // Typing `exit` or `jobs` alone gives the function itself. Say how
            // to call it instead of printing `<builtin:exit>`.
            Ok(Value::HostFn(name) | Value::BuiltinFn(name)) if name == source => {
                println!("{name} is a function, call it with {name}()");
            }
            Ok(value) => println!("{value}"),
            Err(e) => eprintln!("{e}"),
        }
    }

    fn run_command(&mut self, line: &str) {
        // Bound first: the closure borrows `self`, which `run_pipeline` needs too.
        let parsed = parser::parse(line, &mut |var| self.expand(var));
        match parsed {
            Ok(pipeline) => self.run_pipeline(&pipeline),
            Err(e) => eprintln!("{e}"),
        }
    }

    /// Turns `$name` / `$(expr)` into command arguments.
    fn expand(&mut self, var: Var) -> Result<Vec<String>, String> {
        let value = match var {
            Var::Name(name) => match self.script.get(&name) {
                Some(value) => value,
                // Not an rscript variable: fall back to the environment, so
                // things like `$HOME` and `$EDITOR` keep working.
                None => {
                    return env::var(&name)
                        .map(|value| vec![value])
                        .map_err(|_| format!("${name}: undefined variable"));
                }
            },
            Var::Expr(source) => self
                .eval(&source)
                .map_err(|e| format!("$({source}): {e}"))?,
        };
        match value {
            Value::List(items) => items.iter().map(to_arg).collect(),
            value => Ok(vec![to_arg(&value)?]),
        }
    }

    fn run_pipeline(&mut self, pipeline: &[SimpleCommand]) {
        // All processes of a pipeline share one process group, whose id is the
        // pid of the first process. That lets the terminal send Ctrl+C/Ctrl+Z
        // to the whole pipeline, and `fg` resume it as one job.
        let mut pgid: Option<Pid> = None;
        let mut pids = Vec::new();
        let mut input = Input::Terminal;

        for (i, cmd) in pipeline.iter().enumerate() {
            let is_last = i + 1 == pipeline.len();
            // Take this stage's input out of `input`, leaving a placeholder.
            let stage_input = mem::replace(&mut input, Input::Terminal);

            let result = if builtins::is_builtin(&cmd.argv[0]) {
                self.run_builtin_stage(cmd, is_last)
            } else {
                spawn(cmd, stage_input, is_last, pgid).map(|mut child| {
                    let pid = Pid::from_raw(child.id() as i32);
                    if pgid.is_none() {
                        pgid = Some(pid);
                        // Hand over the terminal as early as possible.
                        give_terminal_to(pid);
                    }
                    pids.push(pid);
                    // No stdout pipe means stdout was redirected to a file, so
                    // the next command gets empty input.
                    child
                        .stdout
                        .take()
                        .map_or(Input::Bytes(Vec::new()), Input::Pipe)
                })
            };

            match result {
                Ok(next) => input = next,
                Err(e) => {
                    eprintln!("{e}");
                    break; // Still wait for anything we already started, below.
                }
            }
        }

        let Some(pgid) = pgid else {
            return; // Only builtins ran; nothing to wait for.
        };
        if let JobOutcome::Stopped(pids) = run_in_foreground(pgid, &pids) {
            let command = pipeline
                .iter()
                .map(|c| c.argv.join(" "))
                .collect::<Vec<_>>()
                .join(" | ");
            let id = self.jobs.add(pgid, pids, command.clone());
            report_stopped(id, &command);
        }
    }

    /// Runs a builtin as one stage of a pipeline, returning its output as the
    /// next stage's input.
    fn run_builtin_stage(&mut self, cmd: &SimpleCommand, is_last: bool) -> Result<Input, String> {
        let mut captured = Vec::new();
        let mut stderr: Box<dyn Write> = match &cmd.stderr {
            Some(r) => Box::new(open_redirect(r)?),
            None => Box::new(io::stderr()),
        };
        let mut stdout: Box<dyn Write + '_> = match &cmd.stdout {
            Some(r) => Box::new(open_redirect(r)?),
            None if is_last => Box::new(io::stdout()),
            None => Box::new(&mut captured),
        };

        let result = self
            .run_builtin(&cmd.argv, &mut stdout, &mut stderr)
            .and_then(|()| stdout.flush());
        if let Err(e) = result {
            eprintln!("{}: {}", cmd.argv[0], error_message(&e));
        }

        drop(stdout); // Ends the borrow of `captured`.
        Ok(Input::Bytes(captured))
    }
}

/// One command argument from an rscript value. Strings are used as they are;
/// numbers and booleans as they print. Anything else has no obvious meaning
/// as an argument, so it's an error rather than a guess.
fn to_arg(value: &Value) -> Result<String, String> {
    match value {
        Value::Str(s) => Ok(s.clone()),
        Value::Number(_) | Value::Boolean(_) => Ok(value.to_string()),
        other => Err(format!(
            "a {} can't be used as a command argument",
            rscript::eval::type_name(other)
        )),
    }
}

/// Spawns one external command. `pgid` is the pipeline's process group, or
/// `None` for the first command, which starts a new group.
fn spawn(
    cmd: &SimpleCommand,
    input: Input,
    is_last: bool,
    pgid: Option<Pid>,
) -> Result<Child, String> {
    let name = &cmd.argv[0];
    let mut command = Command::new(name);
    command.args(&cmd.argv[1..]);
    // 0 means "make a new group whose id is my own pid".
    command.process_group(pgid.map_or(0, Pid::as_raw));

    let mut bytes_for_stdin = None;
    match input {
        Input::Terminal => {}
        Input::Pipe(stdout) => {
            command.stdin(stdout);
        }
        Input::Bytes(bytes) if bytes.is_empty() => {
            command.stdin(Stdio::null());
        }
        Input::Bytes(bytes) => {
            command.stdin(Stdio::piped());
            bytes_for_stdin = Some(bytes);
        }
    }

    match &cmd.stdout {
        Some(r) => {
            command.stdout(open_redirect(r)?);
        }
        None if !is_last => {
            command.stdout(Stdio::piped());
        }
        None => {}
    }
    if let Some(r) = &cmd.stderr {
        command.stderr(open_redirect(r)?);
    }

    // SAFETY: see `restore_default_signals`.
    unsafe { command.pre_exec(restore_default_signals) };

    let mut child = command.spawn().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound if !name.contains('/') => format!("{name}: command not found"),
        _ => format!("{name}: {}", error_message(&e)),
    })?;

    if let Some(bytes) = bytes_for_stdin {
        let mut stdin = child.stdin.take().expect("stdin was set to piped");
        // Write from another thread: if we wrote here and the data were bigger
        // than the pipe buffer, we'd block until the child reads, while the
        // child might be blocked waiting for *its* output to be read. Deadlock.
        thread::spawn(move || {
            // An error here just means the child exited without reading it all.
            let _ = stdin.write_all(&bytes);
        });
    }
    Ok(child)
}

fn open_redirect(redirect: &Redirect) -> Result<File, String> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .append(redirect.append)
        // Without this, writing "hi" over "hello world" leaves "hi\nlo world".
        .truncate(!redirect.append)
        .open(&redirect.path)
        .map_err(|e| format!("{}: {}", redirect.path, error_message(&e)))
}

/// Makes `pgid` the terminal's foreground process group: the one that gets
/// Ctrl+C/Ctrl+Z and is allowed to read from the terminal.
fn give_terminal_to(pgid: Pid) {
    // Fails harmlessly when stdin isn't a terminal (e.g. `rshell < script`).
    let _ = tcsetpgrp(io::stdin(), pgid);
}

/// Runs the process group `pgid` in the foreground until all of `pids` exit,
/// or the group is stopped with Ctrl+Z. Used both for new pipelines and `fg`.
fn run_in_foreground(pgid: Pid, pids: &[Pid]) -> JobOutcome {
    give_terminal_to(pgid);
    let mut outcome = JobOutcome::Finished;
    for (i, &pid) in pids.iter().enumerate() {
        match wait_for(pid) {
            ProcessOutcome::Exited => {}
            ProcessOutcome::Interrupted => outcome = JobOutcome::Interrupted,
            ProcessOutcome::Stopped => {
                // Ctrl+Z stops the whole group; earlier processes already exited.
                outcome = JobOutcome::Stopped(pids[i..].to_vec());
                break;
            }
        }
    }
    give_terminal_to(getpgrp());

    if let JobOutcome::Interrupted = outcome {
        println!(); // Move past the "^C" the terminal echoed.
    }
    outcome
}

/// Resumes a stopped job in the foreground (`fg`).
pub fn resume(job: &Job) -> io::Result<JobOutcome> {
    // Give it the terminal *before* waking it up, so it can't hit SIGTTIN by
    // reading from the terminal while still in the background.
    give_terminal_to(job.pgid);
    if let Err(e) = killpg(job.pgid, Signal::SIGCONT) {
        give_terminal_to(getpgrp());
        return Err(e.into());
    }
    Ok(run_in_foreground(job.pgid, &job.pids))
}

enum ProcessOutcome {
    Exited,
    Interrupted,
    Stopped,
}

fn wait_for(pid: Pid) -> ProcessOutcome {
    loop {
        match waitpid(pid, Some(WaitPidFlag::WUNTRACED)) {
            Ok(WaitStatus::Stopped(..)) => return ProcessOutcome::Stopped,
            Ok(WaitStatus::Signaled(_, Signal::SIGINT, _)) => return ProcessOutcome::Interrupted,
            Ok(WaitStatus::Exited(..) | WaitStatus::Signaled(..)) => return ProcessOutcome::Exited,
            // EINTR: interrupted by a signal before anything happened; try again.
            Ok(_) | Err(Errno::EINTR) => continue,
            // ECHILD etc.: there's nothing (left) to wait for.
            Err(_) => return ProcessOutcome::Exited,
        }
    }
}

pub fn report_stopped(job_id: usize, command: &str) {
    println!("\n[{job_id}] Stopped {command}");
}

/// `io::Error`'s message without the " (os error 2)" suffix.
pub fn error_message(e: &io::Error) -> String {
    let msg = e.to_string();
    match msg.find(" (os error") {
        Some(i) => msg[..i].to_string(),
        None => msg,
    }
}
