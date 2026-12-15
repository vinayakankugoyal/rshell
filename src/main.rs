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
    process::exit(shell.exit_code.unwrap_or(0));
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
