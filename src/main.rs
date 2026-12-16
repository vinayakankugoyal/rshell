mod builtins;
mod completion;
mod editor;
mod environment;
mod functions;
mod history;
mod jobs;
mod parser;
mod prompt;
mod shell;

use std::{
    env, fs,
    io::{self, IsTerminal, Read},
    path::Path,
    process,
};

use editor::ReadResult;
use prompt::Prompt;
use shell::{Mode, Shell};

const USAGE: &str = "\
usage: rshell                         start an interactive shell
       rshell FILE [ARGS...]          run an rscript file
       rshell -c COMMANDS [NAME [ARGS...]]
                                      run COMMANDS as command lines, like sh -c
       rshell < FILE                  run rscript read from stdin

Scripts get their ARGS as the list `args`. -l (--login) is accepted and
ignored, for programs that start login shells that way.";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let args = match args.as_slice() {
        ["-l" | "--login", rest @ ..] => rest,
        args => args,
    };

    let status = match args {
        ["-h" | "--help"] => {
            println!("{USAGE}");
            0
        }
        // Like `sh -c`: what other programs run through $SHELL are plain
        // commands (`ssh host ls`), so they run in command mode. `!!` still
        // switches to rscript. NAME is what `sh` would call `$0`.
        ["-c", commands, rest @ ..] => {
            let mut shell = Shell::new();
            shell.set_args(&strings(rest.get(1..).unwrap_or_default()));
            shell.set_mode(Mode::Command);
            run(&mut shell, commands)
        }
        ["-c"] => {
            eprintln!("rshell: -c: missing the commands to run\n{USAGE}");
            2
        }
        [] if io::stdin().is_terminal() => interactive(),
        [] => {
            // Read it all up front, so commands in it see the end of stdin
            // rather than the rest of the script.
            let mut source = String::new();
            match io::stdin().read_to_string(&mut source) {
                Ok(_) => {
                    let mut shell = Shell::new();
                    shell.set_args(&[]);
                    run(&mut shell, &source)
                }
                Err(e) => {
                    eprintln!("rshell: stdin: {}", shell::error_message(&e));
                    1
                }
            }
        }
        [option, ..] if option.starts_with('-') => {
            eprintln!("rshell: {option}: unknown option\n{USAGE}");
            2
        }
        [file, rest @ ..] => match fs::read_to_string(file) {
            Ok(source) => {
                let mut shell = Shell::new();
                shell.set_args(&strings(rest));
                run(&mut shell, &source)
            }
            Err(e) => {
                eprintln!("rshell: {file}: {}", shell::error_message(&e));
                // What other shells use: 127 "not found", 126 "can't read it".
                match e.kind() {
                    io::ErrorKind::NotFound => 127,
                    _ => 126,
                }
            }
        },
    };
    process::exit(status);
}

/// Runs `source` non-interactively, and returns the status to exit with:
/// `exit`'s if it was called, otherwise the last thing that ran's.
fn run(shell: &mut Shell, source: &str) -> i32 {
    let status = shell.run_source(source);
    shell.exit_code.unwrap_or(status)
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

/// The prompt loop. Only an interactive shell reads `~/.rshellrc`, does job
/// control, and saves history.
fn interactive() -> i32 {
    if let Err(e) = shell::enable_job_control() {
        eprintln!("rshell: failed to set up signal handling: {e}");
    }

    let mut shell = Shell::new();

    if let Some(home) = env::var_os("HOME") {
        let rc = Path::new(&home).join(".rshellrc");
        if rc.exists()
            && let Err(e) = shell.source_file(&rc)
        {
            eprintln!("rshell: {}: {}", rc.display(), shell::error_message(&e));
        }
    }

    while shell.exit_code.is_none() {
        let Some(text) = read_input(&mut shell) else {
            break;
        };
        for entry in shell.history_entries(&text) {
            shell.history.push(&entry);
        }
        shell.run_line(&text);
    }

    if let Err(e) = shell.history.save() {
        eprintln!(
            "rshell: failed to save history: {}",
            shell::error_message(&e)
        );
    }
    shell.exit_code.unwrap_or(0)
}

/// Reads one complete piece of input, which may take several lines (see
/// [`Shell::needs_more`]). Returns `None` when it's time to exit.
fn read_input(shell: &mut Shell) -> Option<String> {
    let mut text = String::new();
    loop {
        let prompt = match text.is_empty() {
            true => Prompt::current(shell.mode()),
            false => Prompt::continuation(),
        };
        let context = shell.completion_context(&text);
        match editor::read_line(&prompt, &mut shell.history, &context) {
            Ok(ReadResult::Line(line)) => {
                text.push_str(&line);
                if !shell.needs_more(&text) {
                    return Some(text);
                }
                text.push('\n');
            }
            // Ctrl+C throws away everything typed so far.
            Ok(ReadResult::Interrupted) => return Some(String::new()),
            // Ctrl+D in the middle of multi-line input cancels it; otherwise it exits.
            Ok(ReadResult::Eof) if !text.is_empty() => return Some(String::new()),
            Ok(ReadResult::Eof) => return None,
            Err(e) => {
                eprintln!("rshell: {e}");
                return None;
            }
        }
    }
}
