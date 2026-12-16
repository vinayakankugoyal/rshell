//! Executes parsed pipelines: spawning processes, wiring up pipes and
//! redirects, and waiting for (or suspending) foreground jobs.

use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, PipeReader, PipeWriter, Read, Write},
    mem,
    os::unix::process::CommandExt,
    process::{Child, ChildStdout, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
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
    builtins, completion, environment, functions,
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

/// Whether this shell does job control: runs each pipeline in its own process
/// group, hands it the terminal, and can suspend it with Ctrl+Z. Only an
/// interactive shell does. A script just runs its commands in its own process
/// group, so Ctrl+C stops the whole script, like with other shells.
///
/// It's process-wide (like signal handlers), so a static rather than a field.
static JOB_CONTROL: AtomicBool = AtomicBool::new(false);

fn job_control() -> bool {
    JOB_CONTROL.load(Ordering::Relaxed)
}

/// Turns on job control, for an interactive shell (see [`JOB_CONTROL`]).
pub fn enable_job_control() -> nix::Result<()> {
    JOB_CONTROL.store(true, Ordering::Relaxed);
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

/// The rscript variable holding the environment (see `environment.rs`).
const ENV_VAR: &str = "env";

/// `!-` starts a block of command lines that ends with `-!` on its own line.
const BLOCK_START: &str = "!-";
const BLOCK_END: &str = "-!";

/// The command lines of a `!- ... -!` block.
struct Block<'a> {
    commands: Vec<&'a str>,
    /// Whether the closing `-!` has been seen.
    closed: bool,
}

/// Splits `text` into a block's commands, if it starts with `!-`. Commands may
/// also follow the `!-` on its own line. Blank lines are skipped.
fn parse_block(text: &str) -> Option<Block<'_>> {
    let body = text.trim_start().strip_prefix(BLOCK_START)?;
    let mut commands = Vec::new();
    for line in body.lines().map(str::trim) {
        if line == BLOCK_END {
            return Some(Block {
                commands,
                closed: true,
            });
        }
        if !line.is_empty() {
            commands.push(line);
        }
    }
    Some(Block {
        commands,
        closed: false,
    })
}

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
    /// Every process ended. Holds the exit status of the last one.
    Finished(i32),
    /// Suspended by Ctrl+Z. Holds the processes that haven't exited yet.
    Stopped(Vec<Pid>),
}

/// The exit status shells report for a process killed by signal `n` is
/// 128 + n, so Ctrl+C (SIGINT, 2) is 130.
const fn killed_by(signal: Signal) -> i32 {
    128 + signal as i32
}

/// The status of a command stopped with Ctrl+Z, the same way: 148.
const SUSPENDED: i32 = killed_by(Signal::SIGTSTP);

/// A command's exit status, from what `run_command` returns.
fn status(outcome: Option<i32>) -> i32 {
    outcome.unwrap_or(SUSPENDED)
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
        // Fresh from the process every time, so changes made outside rscript
        // (like the `path` builtin) are never overwritten by a stale copy.
        self.script.set(ENV_VAR, environment::to_record());

        // `self` is lent to rscript as the host, so it can't also lend out
        // `self.script`. Cloning the `Env` is just another handle to it.
        let env = self.script.clone();
        let result = rscript::run_with(source, &env, self);
        let stored = self.store_env();
        match (result, stored) {
            (Ok(_), Err(e)) => Err(rscript::Error::Eval(rscript::EvalError(e))),
            (result, _) => result,
        }
    }

    /// Writes changes to rscript's `env` record to the process environment.
    pub fn store_env(&self) -> Result<(), String> {
        match self.script.get(ENV_VAR) {
            Some(record) => environment::apply(&record),
            None => Ok(()),
        }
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

    /// What tab completion should treat the next line as, given the lines of
    /// unfinished input before it (if any).
    pub fn completion_context(&self, text_so_far: &str) -> completion::Context {
        if self.mode == Mode::Command || parse_block(text_so_far).is_some() {
            completion::Context::Command
        } else {
            completion::Context::Script {
                names: self.script.names(),
            }
        }
    }

    /// Whether `text` is unfinished, so the next line should be added to it:
    /// a `!-` block without its `-!`, or rscript that stops partway, like
    /// `[1,` or `fn(x) ->`.
    pub fn needs_more(&self, text: &str) -> bool {
        if let Some(block) = parse_block(text) {
            return !block.closed;
        }
        let is_script = self.mode == Mode::Script && !text.trim().starts_with(COMMAND_PREFIX);
        // rscript knows its own syntax best.
        is_script && rscript::is_incomplete(text)
    }

    /// How `text` is saved to history: what it would take to run it the same
    /// way from either mode, one line per entry (the history file has one
    /// entry per line).
    pub fn history_entries(&self, text: &str) -> Vec<String> {
        let as_command = |line: &str| match line.starts_with(COMMAND_PREFIX) {
            true => line.to_string(),
            false => format!("{COMMAND_PREFIX} {line}"),
        };
        if let Some(block) = parse_block(text) {
            return block.commands.into_iter().map(as_command).collect();
        }
        let line = text.trim();
        if line.is_empty() || line == COMMAND_PREFIX {
            vec![] // Mode switches aren't worth recalling.
        } else if self.mode == Mode::Command || line.starts_with(COMMAND_PREFIX) {
            vec![as_command(line)] // Command lines are single lines already.
        } else {
            // rscript may span lines; rscript knows how to join them without
            // changing what they mean (strings and comments need care).
            vec![rscript::to_one_line(line)]
        }
    }

    /// Runs one (possibly multi-line) piece of input:
    /// - `!!` on its own switches between script and command mode
    /// - `!! cmd` runs `cmd` as a command in either mode
    /// - `!-`, then command lines, then `-!` runs each command in turn,
    ///   stopping at the first one that fails
    /// - anything else runs as rscript or as a command, depending on the mode
    ///
    /// Returns its exit status: a command's own, 0 for rscript that ran and 1
    /// for rscript that failed.
    pub fn run_line(&mut self, text: &str) -> i32 {
        let line = text.trim();
        if let Some(block) = parse_block(line) {
            self.run_block(&block)
        } else if line == COMMAND_PREFIX {
            self.set_mode(self.mode.toggled());
            0
        } else if let Some(command) = line.strip_prefix(COMMAND_PREFIX) {
            status(self.run_command(command))
        } else {
            match self.mode {
                Mode::Script => self.run_script(line),
                Mode::Command => status(self.run_command(line)),
            }
        }
    }

    /// Runs `text` (a file, or `rshell -c`'s argument) as if typed at the
    /// prompt, one complete piece of input at a time. Blank lines and lines
    /// starting with `#` (including a `#!` first line) are skipped. Returns the
    /// exit status of the last thing that ran.
    pub fn run_source(&mut self, text: &str) -> i32 {
        let mut status = 0;
        let mut input = String::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            input.push_str(line);
            input.push('\n');
            if self.needs_more(&input) {
                continue;
            }
            status = self.run_line(&mem::take(&mut input));
            if self.exit_code.is_some() {
                return status;
            }
        }
        // Unfinished at the end: run it anyway, to get its error.
        if !input.is_empty() {
            status = self.run_line(&input);
        }
        status
    }

    /// Makes `args` (the arguments a script was run with) an rscript list.
    pub fn set_args(&self, args: &[String]) {
        let args = args.iter().cloned().map(Value::Str).collect();
        self.script.set("args", Value::List(args));
    }

    fn run_block(&mut self, block: &Block) -> i32 {
        if !block.closed {
            eprintln!("{BLOCK_START}: missing {BLOCK_END} at the end of the block");
            return 2; // A syntax error.
        }
        for command in &block.commands {
            match self.run_command(command) {
                Some(0) => {}
                Some(status) => {
                    eprintln!("{BLOCK_START}: stopped, `{command}` failed with status {status}");
                    return status;
                }
                None => {
                    eprintln!("{BLOCK_START}: stopped, `{command}` was suspended");
                    return SUSPENDED;
                }
            }
            if self.exit_code.is_some() {
                break;
            }
        }
        0
    }

    fn run_script(&mut self, source: &str) -> i32 {
        match self.eval(source) {
            Ok(Value::Nil) => {}
            // Typing `exit` or `jobs` alone gives the function itself. Say how
            // to call it instead of printing `<builtin:exit>`.
            Ok(Value::HostFn(name) | Value::BuiltinFn(name)) if name == source => {
                println!("{name} is a function, call it with {name}()");
            }
            Ok(value) => println!("{}", rscript::show(&value)),
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        }
        0
    }

    /// Runs a command line; returns its exit status, or `None` if it was
    /// stopped with Ctrl+Z.
    fn run_command(&mut self, line: &str) -> Option<i32> {
        // Bound first: the closure borrows `self`, which `run_pipeline` needs too.
        let parsed = parser::parse(line, &mut |var| self.expand(var));
        match parsed {
            Ok(pipeline) => self.run_pipeline(&pipeline, &Outputs::default()),
            Err(e) => {
                eprintln!("{e}");
                Some(2) // What other shells use for a syntax error.
            }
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

    /// Runs `pipeline` in the foreground and returns its exit status (the last
    /// command's), or `None` if it was stopped with Ctrl+Z.
    fn run_pipeline(&mut self, pipeline: &[SimpleCommand], outputs: &Outputs) -> Option<i32> {
        // All processes of a pipeline share one process group, whose id is the
        // pid of the first process. That lets the terminal send Ctrl+C/Ctrl+Z
        // to the whole pipeline, and `fg` resume it as one job.
        let mut pgid: Option<Pid> = None;
        let mut pids = Vec::new();
        let mut input = Input::Terminal;
        // Set if a stage couldn't start; the pipeline's status is then its status.
        let mut failed = None;

        for (i, cmd) in pipeline.iter().enumerate() {
            let is_last = i + 1 == pipeline.len();
            // Take this stage's input out of `input`, leaving a placeholder.
            let stage_input = mem::replace(&mut input, Input::Terminal);

            let result = if builtins::is_builtin(&cmd.argv[0]) {
                self.run_builtin_stage(cmd, is_last, outputs)
                    .map_err(Failure::from)
            } else {
                spawn(cmd, stage_input, is_last, pgid, outputs).map(|mut child| {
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
                Err(failure) => {
                    outputs.report(&failure.message);
                    failed = Some(failure.status);
                    break; // Still wait for anything we already started, below.
                }
            }
        }

        // Builtins don't have an exit status; count them as successful.
        let last_is_builtin = pipeline
            .last()
            .is_some_and(|cmd| builtins::is_builtin(&cmd.argv[0]));
        let status = match pgid {
            None => 0, // Only builtins ran; nothing to wait for.
            Some(pgid) => match run_in_foreground(pgid, &pids) {
                JobOutcome::Finished(status) => status,
                JobOutcome::Stopped(pids) => {
                    let command = pipeline
                        .iter()
                        .map(|c| c.argv.join(" "))
                        .collect::<Vec<_>>()
                        .join(" | ");
                    let id = self.jobs.add(pgid, pids, command.clone());
                    report_stopped(id, &command);
                    return None;
                }
            },
        };
        Some(failed.unwrap_or(if last_is_builtin { 0 } else { status }))
    }

    /// Runs a command line like `run_command`, but collects its output instead
    /// of showing it (for `sh()`). Fails if it can't be parsed or is stopped.
    pub fn capture(&mut self, line: &str) -> Result<Captured, String> {
        let pipeline = parser::parse(line, &mut |var| self.expand(var))?;

        let (out_reader, out_writer) = io::pipe().map_err(|e| error_message(&e))?;
        let (err_reader, err_writer) = io::pipe().map_err(|e| error_message(&e))?;
        // Read while the pipeline runs: a pipe only buffers so much, so if we
        // waited first, a command with lots of output would block writing to
        // it, while we'd block waiting for the command. Deadlock.
        let read_all = |mut reader: PipeReader| {
            thread::spawn(move || {
                let mut bytes = Vec::new();
                // An error just means we get what was read up to there.
                let _ = reader.read_to_end(&mut bytes);
                bytes
            })
        };
        let out_thread = read_all(out_reader);
        let err_thread = read_all(err_reader);

        let outputs = Outputs {
            stdout: Some(out_writer),
            stderr: Some(err_writer),
        };
        let status = self.run_pipeline(&pipeline, &outputs);
        // Close our copies of the write ends. Once every process is done with
        // theirs too, the readers see end-of-file and finish.
        drop(outputs);

        let Some(status) = status else {
            // The readers finish when the job does; there's no one to give the
            // output to then.
            return Err("stopped, so its output is lost (see jobs())".to_string());
        };
        let text = |thread: thread::JoinHandle<Vec<u8>>| {
            let bytes = thread.join().unwrap_or_default();
            // Like `$(...)` in other shells, drop the trailing newline(s).
            String::from_utf8_lossy(&bytes)
                .trim_end_matches('\n')
                .to_string()
        };
        Ok(Captured {
            status,
            out: text(out_thread),
            err: text(err_thread),
        })
    }

    /// Runs a builtin as one stage of a pipeline, returning its output as the
    /// next stage's input.
    fn run_builtin_stage(
        &mut self,
        cmd: &SimpleCommand,
        is_last: bool,
        outputs: &Outputs,
    ) -> Result<Input, String> {
        let mut captured = Vec::new();
        let mut stderr: Box<dyn Write> = match &cmd.stderr {
            Some(r) => Box::new(open_redirect(r)?),
            None => outputs.stderr()?,
        };
        let mut stdout: Box<dyn Write + '_> = match &cmd.stdout {
            Some(r) => Box::new(open_redirect(r)?),
            None if is_last => outputs.stdout()?,
            None => Box::new(&mut captured),
        };

        let result = self
            .run_builtin(&cmd.argv, &mut stdout, &mut stderr)
            .and_then(|()| stdout.flush());
        if let Err(e) = result {
            let _ = writeln!(stderr, "{}: {}", cmd.argv[0], error_message(&e));
        }

        drop(stdout); // Ends the borrow of `captured`.
        Ok(Input::Bytes(captured))
    }
}

/// A command line's collected output, from [`Shell::capture`].
pub struct Captured {
    pub status: i32,
    pub out: String,
    pub err: String,
}

/// Where a pipeline's output goes when it isn't redirected: the terminal
/// (`None`), or pipes the shell reads from (for [`Shell::capture`]).
#[derive(Default)]
struct Outputs {
    stdout: Option<PipeWriter>,
    stderr: Option<PipeWriter>,
}

impl Outputs {
    fn stdout(&self) -> Result<Box<dyn Write>, String> {
        match &self.stdout {
            Some(pipe) => Ok(Box::new(clone_pipe(pipe)?)),
            None => Ok(Box::new(io::stdout())),
        }
    }

    fn stderr(&self) -> Result<Box<dyn Write>, String> {
        match &self.stderr {
            Some(pipe) => Ok(Box::new(clone_pipe(pipe)?)),
            None => Ok(Box::new(io::stderr())),
        }
    }

    /// Shows an error message wherever this pipeline's errors go.
    fn report(&self, message: &str) {
        match &self.stderr {
            Some(pipe) => {
                // Writing needs `&mut` of a writer; here the writer is `&PipeWriter`
                // itself (pipes, like files, can be written through a shared reference).
                let mut pipe: &PipeWriter = pipe;
                let _ = writeln!(pipe, "{message}");
            }
            None => eprintln!("{message}"),
        }
    }
}

fn clone_pipe(pipe: &PipeWriter) -> Result<PipeWriter, String> {
    pipe.try_clone().map_err(|e| error_message(&e))
}

/// A pipeline stage that couldn't start, and the exit status that stands for.
struct Failure {
    message: String,
    status: i32,
}

impl From<String> for Failure {
    /// A general failure, like a redirect to a file that can't be created.
    fn from(message: String) -> Self {
        Failure { message, status: 1 }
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
    outputs: &Outputs,
) -> Result<Child, Failure> {
    let name = &cmd.argv[0];
    let mut command = Command::new(name);
    command.args(&cmd.argv[1..]);
    if job_control() {
        // 0 means "make a new group whose id is my own pid".
        command.process_group(pgid.map_or(0, Pid::as_raw));
        // SAFETY: see `restore_default_signals`.
        unsafe { command.pre_exec(restore_default_signals) };
    }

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
        None => {
            if let Some(pipe) = &outputs.stdout {
                command.stdout(clone_pipe(pipe)?);
            }
        }
    }
    match &cmd.stderr {
        Some(r) => {
            command.stderr(open_redirect(r)?);
        }
        None => {
            if let Some(pipe) = &outputs.stderr {
                command.stderr(clone_pipe(pipe)?);
            }
        }
    }

    // The statuses other shells use: 127 "not found", 126 "can't run it".
    let mut child = command.spawn().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound if !name.contains('/') => Failure {
            message: format!("{name}: command not found"),
            status: 127,
        },
        _ => Failure {
            message: format!("{name}: {}", error_message(&e)),
            status: 126,
        },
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
    // Without job control the terminal isn't ours to give: a script run in
    // the background would otherwise take it from the shell that started it.
    if job_control() {
        let _ = tcsetpgrp(io::stdin(), pgid);
    }
}

/// Runs the process group `pgid` in the foreground until all of `pids` exit,
/// or the group is stopped with Ctrl+Z. Used both for new pipelines and `fg`.
fn run_in_foreground(pgid: Pid, pids: &[Pid]) -> JobOutcome {
    give_terminal_to(pgid);
    // `pids` are in pipeline order, so the last status set is the last command's.
    let mut outcome = JobOutcome::Finished(0);
    let mut interrupted = false;
    for (i, &pid) in pids.iter().enumerate() {
        match wait_for(pid) {
            ProcessOutcome::Exited(status) => outcome = JobOutcome::Finished(status),
            ProcessOutcome::Interrupted => {
                interrupted = true;
                outcome = JobOutcome::Finished(killed_by(Signal::SIGINT));
            }
            ProcessOutcome::Stopped => {
                // Ctrl+Z stops the whole group; earlier processes already exited.
                outcome = JobOutcome::Stopped(pids[i..].to_vec());
                break;
            }
        }
    }
    give_terminal_to(getpgrp());

    if interrupted && job_control() {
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
    /// Ended, with this exit status.
    Exited(i32),
    /// Killed by Ctrl+C.
    Interrupted,
    Stopped,
}

fn wait_for(pid: Pid) -> ProcessOutcome {
    // WUNTRACED: also return when it's stopped (Ctrl+Z), not just when it ends.
    let flags = job_control().then_some(WaitPidFlag::WUNTRACED);
    loop {
        match waitpid(pid, flags) {
            Ok(WaitStatus::Stopped(..)) => return ProcessOutcome::Stopped,
            Ok(WaitStatus::Exited(_, status)) => return ProcessOutcome::Exited(status),
            Ok(WaitStatus::Signaled(_, Signal::SIGINT, _)) => return ProcessOutcome::Interrupted,
            Ok(WaitStatus::Signaled(_, signal, _)) => {
                return ProcessOutcome::Exited(killed_by(signal));
            }
            // EINTR: interrupted by a signal before anything happened; try again.
            Ok(_) | Err(Errno::EINTR) => continue,
            // ECHILD etc.: there's nothing (left) to wait for, and no status to report.
            Err(_) => return ProcessOutcome::Exited(0),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn block(text: &str) -> Option<(Vec<&str>, bool)> {
        parse_block(text).map(|b| (b.commands, b.closed))
    }

    #[test]
    fn parses_blocks() {
        assert_eq!(
            block("!-\n  ls\n\n  pwd\n-!\n"),
            Some((vec!["ls", "pwd"], true))
        );
        assert_eq!(block("!- ls\npwd"), Some((vec!["ls", "pwd"], false)));
        assert_eq!(block("!!ls"), None);
        assert_eq!(block("fib(2)"), None);
    }
}
