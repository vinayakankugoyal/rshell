mod builtins;
mod completion;
mod editor;
mod functions;
mod history;
mod jobs;
mod parser;
mod prompt;
mod shell;

use std::{env, path::Path, process};

use editor::ReadResult;
use prompt::Prompt;
use shell::Shell;

fn main() {
    if let Err(e) = shell::ignore_job_control_signals() {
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
        let prompt = Prompt::current(shell.mode());
        match editor::read_line(&prompt, &mut shell.history) {
            Ok(ReadResult::Line(line)) => {
                if let Some(entry) = shell.history_entry(&line) {
                    shell.history.push(&entry);
                }
                shell.run_line(&line);
            }
            Ok(ReadResult::Eof) => break,
            Err(e) => {
                eprintln!("rshell: {e}");
                break;
            }
        }
    }

    if let Err(e) = shell.history.save() {
        eprintln!(
            "rshell: failed to save history: {}",
            shell::error_message(&e)
        );
    }
    process::exit(shell.exit_code.unwrap_or(0));
}
