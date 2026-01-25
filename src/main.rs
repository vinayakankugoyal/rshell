mod autocomplete;
mod history;
mod jobs;
mod tokenize;
mod prompt;

use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEvent, KeyModifiers},
    execute,
    style::{Color, ResetColor, SetForegroundColor},
    terminal::{disable_raw_mode, enable_raw_mode},
};
use jobs::{JobStatus, Jobs};
use nix::{
    sys::{
        signal::{kill, Signal},
        wait::{waitpid, WaitPidFlag, WaitStatus},
    },
    unistd::Pid,
};
use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, BufRead, BufReader, Write},
    os::unix::process::CommandExt,
    process::{Command, Stdio, exit},
};

use crate::{autocomplete::Autocomplete, history::History, tokenize::tokenize};

fn main() -> io::Result<()> {
    ctrlc::set_handler(move || {
        // Just ignore it, we handle it manually in raw mode
    })
    .expect("Error setting Ctrl-C handler");

    // Ignore SIGTSTP so the shell itself doesn't get suspended
    unsafe {
        nix::sys::signal::signal(
            nix::sys::signal::Signal::SIGTSTP,
            nix::sys::signal::SigHandler::SigIgn,
        )
        .expect("Error setting SIGTSTP handler");
    }

    let mut autocomplete = Autocomplete::new();

    let mut command = String::new();
    let mut command_idx: Option<i32> = None;

    let mut history = History::new();
    let mut jobs = Jobs::new();
    let mut gray_match: Option<String> = None;

    let mut prompt = prompt::prompt();

    enable_raw_mode()?;

    if let Ok(home) = env::var("HOME") {
        let rshellrc = std::path::Path::new(&home).join(".rshellrc");
        print!("sourcing ~/.rshellrc\n\r");
        io::stdout().flush()?;
        if rshellrc.exists() {
            let cmd = format!("source {}", rshellrc.display());
            handle_command(
                &cmd,
                &mut history,
                &mut autocomplete,
                &mut jobs,
                &mut prompt,
            );
        }
    }

    print!("{} ", prompt);
    io::stdout().flush()?;

    loop {
        let event = event::read()?;

        match event {
            Event::Key(KeyEvent {
                code, modifiers, ..
            }) => {
                match modifiers {
                    KeyModifiers::CONTROL => match code {
                        KeyCode::Char('w') => {
                            if command.is_empty() {
                                print!("\x07");
                                io::stdout().flush()?;
                            } else {
                                match command_idx {
                                    None => match command.trim_end().rfind(" ") {
                                        None => {
                                            command = String::from("");
                                            command_idx = None;
                                            gray_match = None;
                                            print!("\r\x1b[K");
                                            print!("{} {}", prompt, command);
                                            io::stdout().flush()?;
                                        }
                                        Some(match_idx) => {
                                            command = command[0..match_idx + 1].to_string();
                                            print!("\r\x1b[K");
                                            print!("{} {}", prompt, command);
                                            io::stdout().flush()?;
                                        }
                                    },
                                    _ => todo!(),
                                }
                            }
                        }
                        KeyCode::Char('c') => {
                            command.clear();
                            command_idx = None;
                            gray_match = None;
                            print!("^C\r\n{} ", prompt);
                            io::stdout().flush()?;
                        }
                        _ => {
                            continue;
                        }
                    },
                    KeyModifiers::ALT => {
                        match code {
                            KeyCode::Left | KeyCode::Char('b') => {
                                if command.is_empty() {
                                    print!("\x07");
                                    io::stdout().flush()?;
                                } else {
                                    match command_idx {
                                        None => match command.rfind(" ") {
                                            None => {
                                                command_idx = Some(0);
                                                execute!(
                                                    io::stdout(),
                                                    cursor::MoveLeft(command.len() as u16)
                                                )?;
                                            }
                                            Some(match_idx) => {
                                                let to_move = command.len() - match_idx - 1;
                                                command_idx = Some(match_idx as i32 + 1);
                                                execute!(
                                                    io::stdout(),
                                                    cursor::MoveLeft(to_move as u16)
                                                )?;
                                            }
                                        },
                                        Some(idx) => {
                                            if idx == 0 {
                                                print!("\x07");
                                                io::stdout().flush()?;
                                            } else {
                                                match command[0..(idx as usize - 1)].rfind(" ") {
                                                    None => {
                                                        command_idx = Some(0);
                                                        execute!(
                                                            io::stdout(),
                                                            cursor::MoveLeft(idx as u16)
                                                        )?;
                                                    }
                                                    Some(match_idx) => {
                                                        let to_move = idx - match_idx as i32 - 1;
                                                        command_idx = Some(match_idx as i32 + 1);
                                                        execute!(
                                                            io::stdout(),
                                                            cursor::MoveLeft(to_move as u16)
                                                        )?;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            KeyCode::Right | KeyCode::Char('f') => {
                                if command.is_empty() {
                                    print!("\x07");
                                    io::stdout().flush()?;
                                } else {
                                    match command_idx {
                                        None => {
                                            print!("\x07");
                                            io::stdout().flush()?;
                                        }
                                        Some(idx) => {
                                            match command[idx as usize..].find(" ") {
                                                None => {
                                                    // Move to the end.
                                                    command_idx = None;
                                                    let to_move = command.len() - idx as usize;
                                                    execute!(
                                                        io::stdout(),
                                                        cursor::MoveRight(to_move as u16)
                                                    )?;
                                                }
                                                Some(match_idx) => {
                                                    let mut to_move = match_idx as i32 + 1;
                                                    if to_move as usize > command.len() {
                                                        command_idx = None;
                                                        to_move = command.len() as i32 - idx;
                                                    } else {
                                                        command_idx = Some(idx + to_move);
                                                    }
                                                    execute!(
                                                        io::stdout(),
                                                        cursor::MoveRight(to_move as u16)
                                                    )?;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    KeyModifiers::SHIFT => {
                        match code {
                            KeyCode::Char(c) => {
                                match command_idx {
                                    None => {
                                        command.push(c);
                                        print!("\r\x1b[K");
                                        print!("{} {}", prompt, command);

                                        gray_match = history.find_match(&command);

                                        if let Some(matched_command) = &gray_match {
                                            execute!(
                                                io::stdout(),
                                                SetForegroundColor(Color::Grey)
                                            )?;
                                            print!(
                                                "{}",
                                                &matched_command
                                                    [command.len()..matched_command.len()]
                                            );
                                            execute!(io::stdout(), ResetColor)?;
                                            execute!(
                                                io::stdout(),
                                                cursor::MoveLeft(
                                                    (matched_command.len() - command.len()) as u16
                                                )
                                            )?;
                                        }

                                        io::stdout().flush()?;
                                    }
                                    Some(idx) => {
                                        command.insert(idx as usize, c);
                                        gray_match = None; // Clear old gray match since command changed
                                        print!("\r\x1b[K");
                                        print!("{} {}", prompt, command);
                                        // Move cursor to position after inserted character (prompt + space + idx + 2)
                                        execute!(
                                            io::stdout(),
                                            cursor::MoveToColumn(
                                                (prompt.length as i32 + idx + 2) as u16
                                            )
                                        )?;
                                        command_idx = Some(idx + 1);
                                        io::stdout().flush()?;
                                    }
                                }
                            }
                            _ => todo!(),
                        }
                    }
                    KeyModifiers::NONE => {
                        match code {
                            KeyCode::Enter => {
                                print!("\r\n");
                                io::stdout().flush()?;
                                history.push(&command);
                                handle_command(
                                    &command,
                                    &mut history,
                                    &mut autocomplete,
                                    &mut jobs,
                                    &mut prompt,
                                );
                                prompt = prompt::prompt();
                                command.clear();
                                command_idx = None;
                                print!("\r{} ", prompt);
                                io::stdout().flush()?;
                                history.reset_history_arrow();
                            }
                            KeyCode::Char(c) => {
                                match command_idx {
                                    None => {
                                        command.push(c);
                                        print!("\r\x1b[K");
                                        print!("{} {}", prompt, command);

                                        gray_match = history.find_match(&command);

                                        if let Some(matched_command) = &gray_match {
                                            execute!(
                                                io::stdout(),
                                                SetForegroundColor(Color::Grey)
                                            )?;
                                            print!(
                                                "{}",
                                                &matched_command
                                                    [command.len()..matched_command.len()]
                                            );
                                            execute!(io::stdout(), ResetColor)?;
                                            execute!(
                                                io::stdout(),
                                                cursor::MoveLeft(
                                                    (matched_command.len() - command.len()) as u16
                                                )
                                            )?;
                                        }

                                        io::stdout().flush()?;
                                    }
                                    Some(idx) => {
                                        command.insert(idx as usize, c);
                                        gray_match = None; // Clear old gray match since command changed
                                        print!("\r\x1b[K");
                                        print!("{} {}", prompt, command);
                                        // Move cursor to position after inserted character (prompt + space + idx + 2)
                                        execute!(
                                            io::stdout(),
                                            cursor::MoveToColumn(
                                                (prompt.length as i32 + idx + 2) as u16
                                            )
                                        )?;
                                        command_idx = Some(idx + 1);
                                        io::stdout().flush()?;
                                    }
                                }
                            }
                            KeyCode::Backspace => {
                                match command_idx {
                                    None => {
                                        if !command.is_empty() {
                                            command.pop();
                                            print!("\r\x1b[K");
                                            print!("{} {}", prompt, command);

                                            if !command.is_empty() {
                                                gray_match = history.find_match(&command);

                                                if let Some(matched_command) = &gray_match {
                                                    execute!(
                                                        io::stdout(),
                                                        SetForegroundColor(Color::Grey)
                                                    )?;
                                                    print!(
                                                        "{}",
                                                        &matched_command
                                                            [command.len()..matched_command.len()]
                                                    );
                                                    execute!(io::stdout(), ResetColor)?;
                                                    execute!(
                                                        io::stdout(),
                                                        cursor::MoveLeft(
                                                            (matched_command.len() - command.len())
                                                                as u16
                                                        )
                                                    )?;
                                                }
                                            } else {
                                                gray_match = None;
                                            }

                                            io::stdout().flush()?;
                                        }
                                    }
                                    Some(mut idx) => {
                                        if idx <= 0 {
                                            print!("\x07");
                                            io::stdout().flush()?;
                                        } else {
                                            idx = idx - 1;
                                            command.remove(idx as usize);
                                            gray_match = None; // Clear old gray match since command changed
                                            print!("\r\x1b[K");
                                            print!("{} {}", prompt, command);
                                            // Move cursor to position after deletion
                                            execute!(
                                                io::stdout(),
                                                cursor::MoveToColumn(
                                                    (prompt.length as i32 + idx + 1) as u16
                                                )
                                            )?;
                                            command_idx = Some(idx);
                                            io::stdout().flush()?;
                                        }
                                    }
                                }
                            }
                            KeyCode::Down => match history.move_down() {
                                None => {}
                                Some(historic_command) => {
                                    print!("\r\x1b[K");
                                    print!("{} {}", prompt, historic_command);
                                    command = historic_command;
                                    io::stdout().flush()?;
                                }
                            },
                            KeyCode::Up => match history.move_up() {
                                None => {}
                                Some(historic_command) => {
                                    print!("\r\x1b[K");
                                    print!("{} {}", prompt, historic_command);
                                    io::stdout().flush()?;
                                    command = historic_command;
                                }
                            },
                            KeyCode::Left => {
                                if command.is_empty() {
                                    print!("\x07");
                                    io::stdout().flush()?;
                                } else {
                                    match command_idx {
                                        None => {
                                            let idx = command.len() - 1;
                                            command_idx = Some(idx as i32);
                                            gray_match = None;
                                            print!("\r\x1b[K");
                                            print!("{} {}", prompt, command);
                                            execute!(
                                                io::stdout(),
                                                cursor::MoveToColumn(
                                                    (idx + prompt.length + 1) as u16
                                                )
                                            )?;
                                            io::stdout().flush()?;
                                        }
                                        Some(mut idx) => {
                                            if idx == 0 {
                                                print!("\x07");
                                                io::stdout().flush()?;
                                            } else {
                                                idx = idx - 1;
                                                command_idx = Some(idx);
                                                execute!(io::stdout(), cursor::MoveLeft(1))?;
                                            }
                                        }
                                    }
                                }
                            }
                            KeyCode::Right => match command_idx {
                                None => match &gray_match {
                                    None => {
                                        print!("\x07");
                                        io::stdout().flush()?;
                                    }
                                    Some(matched_command) => {
                                        command = matched_command.clone();
                                        print!("\r\x1b[K");
                                        print!("{} {}", prompt, command);
                                        io::stdout().flush()?;
                                    }
                                },
                                Some(idx) => {
                                    if idx >= (command.len() as i32) - 1 {
                                        command_idx = None;
                                    } else {
                                        command_idx = Some(idx + 1);
                                    }
                                    execute!(io::stdout(), cursor::MoveRight(1))?;
                                }
                            },
                            KeyCode::Tab => {
                                if command_idx.is_some() {
                                    io::stdout().write_all(b"\x07")?;
                                    io::stdout().flush()?;
                                    continue;
                                }

                                if command.ends_with(" ") {
                                    match autocomplete.complete_space() {
                                        None => {
                                            io::stdout().write_all(b"\x07")?;
                                            io::stdout().flush()?;
                                            continue;
                                        }
                                        Some(found_executables) => match found_executables.len() {
                                            0 => {
                                                io::stdout().write_all(b"\x07")?;
                                                io::stdout().flush()?;
                                                continue;
                                            }
                                            1 => {
                                                let options: Vec<&str> = found_executables
                                                    .iter()
                                                    .map(|s| s.as_str())
                                                    .collect();

                                                let found_prediction = options.join("");

                                                command.push_str(&found_prediction);
                                                continue;
                                            }
                                            _ => {
                                                let mut options: Vec<&str> = found_executables
                                                    .iter()
                                                    .map(|s| s.as_str())
                                                    .collect();
                                                options.sort();
                                                print_grid(&options);
                                                print!("{} {}", prompt, command);
                                                io::stdout().flush()?;
                                                continue;
                                            }
                                        },
                                    }
                                }

                                let command_set = tokenize::tokenize(&command);

                                match autocomplete.complete_commandset(&command_set) {
                                    None => {
                                        io::stdout().write_all(b"\x07")?;
                                        io::stdout().flush()?;
                                        continue;
                                    }
                                    Some(found_executables) => match found_executables.len() {
                                        0 => {
                                            io::stdout().write_all(b"\x07")?;
                                            io::stdout().flush()?;
                                            continue;
                                        }
                                        1 => {
                                            let options: Vec<&str> = found_executables
                                                .iter()
                                                .map(|s| s.as_str())
                                                .collect();
                                            command.push_str(&options.join(""));
                                            print!("\r\x1b[K");
                                            print!("{} {}", prompt, command);
                                            io::stdout().flush()?;
                                        }
                                        _ => {
                                            let mut options: Vec<&str> = found_executables
                                                .iter()
                                                .map(|s| s.as_str())
                                                .collect();
                                            options.sort();
                                            print_grid(&options);
                                            print!("{} {}", prompt, command);
                                            io::stdout().flush()?;
                                        }
                                    },
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

fn execute_builtin(
    command: &Vec<&str>,
    history: &mut history::History,
    autocomplete: &mut autocomplete::Autocomplete,
    jobs: &mut Jobs,
    prompt: &mut prompt::Prompt,
) -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::new();

    if command.is_empty() {
        return buf;
    }

    match command[0] {
        "exit" => {
            history.append();
            disable_raw_mode().unwrap();
            exit(0);
        }
        "echo" => {
            writeln!(buf, "{}", command[1..].join(" ")).unwrap_or_default();
        }
        "type" => {
            for item in command[1..].iter() {
                match autocomplete.get_path(item) {
                    None => {
                        writeln!(buf, "{}: not found", item).unwrap_or_default();
                    }
                    Some(path) => {
                        if path.is_empty() {
                            writeln!(buf, "{} is a shell builtin", item).unwrap_or_default();
                        } else {
                            writeln!(buf, "{} is {}", item, path).unwrap_or_default();
                        }
                    }
                }
            }
        }
        "pwd" => {
            let pwd = env::current_dir().unwrap_or_default();
            writeln!(buf, "{}", pwd.display()).unwrap_or_default();
        }
        "cd" => {
            if command.len() == 2 {
                let mut path = command[1].to_string();
                if command[1] == "~" {
                    path = env::var("HOME").unwrap_or_default();
                }
                match env::set_current_dir(&path) {
                    Ok(_) => {
                        *prompt = prompt::prompt();
                    }
                    Err(_) => {
                        writeln!(buf, "cd: {}: No such file or directory", path)
                            .unwrap_or_default();
                    }
                }
            } else {
                writeln!(buf, "incorrect usage of cd").unwrap_or_default();
            }
        }
        "history" => {
            match command.len() {
                1 => {
                    history.show(&mut buf);
                    // io::stdout().flush().unwrap_or_default();
                }
                2 => {
                    match command[1].parse::<usize>() {
                        Ok(val) => {
                            history.show_n(val, &mut buf);
                            // io::stdout().flush().unwrap_or_default();
                        }
                        Err(_) => {
                            write!(buf, "incorrect usage of history\r\n").unwrap_or_default();
                            // io::stdout().flush().unwrap_or_default();
                        }
                    }
                }
                3 => match command[1] {
                    "-r" => {
                        history.read_file(command[2]);
                    }
                    "-w" => {
                        history.write_file(command[2]);
                    }
                    "-a" => {
                        history.append_file(command[2]);
                    }
                    _ => {
                        write!(buf, "incorrect usage of history\r\n").unwrap_or_default();
                    }
                },
                _ => {
                    write!(buf, "incorrect usage of history\r\n").unwrap_or_default();
                }
            }
        }
        "path" => match command.len() {
            1 => {
                autocomplete.showpath(&mut buf);
            }
            2 => {
                writeln!(buf, "incorrect usage").unwrap_or_default();
            }
            _ => match command[1] {
                "-a" => {
                    autocomplete.addpaths(&mut buf, &command[2..]);
                }
                "-p" => {
                    for p in &command[2..] {
                        autocomplete.pushpath(&mut buf, p);
                    }
                }
                "-r" => {
                    autocomplete.removepaths(&mut buf, &command[2..]);
                }
                _ => {
                    writeln!(buf, "incorrect usage").unwrap_or_default();
                }
            },
        },
        "source" => match command.len() {
            2 => match File::open(command[1]) {
                Ok(f) => {
                    let mut reader = BufReader::new(f);

                    loop {
                        let mut buf = String::from("");
                        let bytes_read = reader.read_line(&mut buf).unwrap_or(0);
                        if bytes_read == 0 {
                            break;
                        }

                        handle_command(&buf, history, autocomplete, jobs, prompt);
                    }
                }
                Err(e) => {
                    writeln!(buf, "{}", e).unwrap_or_default();
                }
            },
            _ => {}
        },
        "jobs" => {
            for job in jobs.list() {
                writeln!(buf, "[{}] {} {}", job.id, job.status, job.command).unwrap_or_default();
            }
        }
        "fg" => {
            let job_data = if command.len() > 1 {
                if let Ok(id) = command[1].parse::<usize>() {
                    jobs.get_by_id(id).map(|j| (j.pid, j.command.clone(), j.id))
                } else {
                    None
                }
            } else {
                jobs.get_last().map(|j| (j.pid, j.command.clone(), j.id))
            };

            if let Some((pid, command_str, job_id)) = job_data {
                writeln!(buf, "{}", command_str).unwrap_or_default();
                // Send SIGCONT to resume the process
                kill(pid, Signal::SIGCONT).unwrap_or_default();

                // Wait for it again (foreground)
                loop {
                    match waitpid(pid, Some(WaitPidFlag::WUNTRACED)) {
                        Ok(WaitStatus::Exited(_, _)) | Ok(WaitStatus::Signaled(_, _, _)) => {
                            // Job finished, remove it
                            jobs.remove(job_id);
                            break;
                        }
                        Ok(WaitStatus::Stopped(_, _)) => {
                            // Job stopped again
                            if let Some(j) = jobs.get_by_id(job_id) {
                                j.status = JobStatus::Stopped;
                            }
                            writeln!(buf, "\r\n[{}] Stopped {}", job_id, command_str)
                                .unwrap_or_default();
                            break;
                        }
                        Ok(WaitStatus::Continued(_)) => {}
                        Err(_) => {
                            break;
                        }
                        _ => {}
                    }
                }
            } else {
                writeln!(buf, "fg: current: no such job").unwrap_or_default();
            }
        }
        _ => {}
    }

    return buf;
}

fn handle_command(
    command: &str,
    history: &mut history::History,
    autocomplete: &mut autocomplete::Autocomplete,
    jobs: &mut Jobs,
    prompt: &mut prompt::Prompt,
) {
    let command_set = tokenize::tokenize(&command);

    process_commands(&command_set, history, autocomplete, jobs, prompt);
}

fn process_commands(
    command_set: &tokenize::CommandSet,
    history: &mut history::History,
    autocomplete: &mut autocomplete::Autocomplete,
    jobs: &mut Jobs,
    prompt: &mut prompt::Prompt,
) {
    disable_raw_mode().unwrap();

    let num_cmds = command_set.commands.len();
    let mut prev_stdout: Option<std::process::ChildStdout> = None;
    let mut prev_data: Option<Vec<u8>> = None;
    let mut children: Vec<(std::process::Child, String)> = Vec::new(); // Store command string too

    for (idx, command) in command_set.commands.iter().enumerate() {
        if command.is_empty() {
            continue;
        }

        if !command[0].starts_with("/")
            && !command[0].starts_with("./")
            && autocomplete.get_path(command[0].as_str()).is_none()
        {
            println!("{}: command not found", command[0]);
            enable_raw_mode().unwrap();
            return;
        }

        let is_last = idx == num_cmds - 1;

        if autocomplete.is_builtin(&command[0]) {
            // Handle builtin commands
            let parts_refs: Vec<&str> = command.iter().map(|s| s.as_str()).collect();
            let output = execute_builtin(&parts_refs, history, autocomplete, jobs, prompt);

            if is_last {
                match &command_set.stdout {
                    None => {
                        io::stdout().write_all(&output).unwrap_or_default();
                    }
                    Some(file) => {
                        match OpenOptions::new()
                            .create(true)
                            .append(command_set.stdout_append)
                            .write(true)
                            .open(file)
                        {
                            Ok(f) => {
                                let mut writer = io::BufWriter::new(f);
                                writer.write_all(&output).unwrap_or_default();
                            }
                            Err(_) => {
                                println!("No such file or directory");
                                enable_raw_mode().unwrap();
                                return;
                            }
                        }
                    }
                }
                match &command_set.stderr {
                    None => {}
                    Some(file) => {
                        match OpenOptions::new()
                            .create(true)
                            .append(command_set.stderr_append)
                            .write(true)
                            .open(file)
                        {
                            Ok(_) => {}
                            Err(_) => {
                                println!("No such file or directory");
                                enable_raw_mode().unwrap();
                                return;
                            }
                        }
                    }
                }
            } else {
                // Store output to pass to next command
                prev_data = Some(output);
                prev_stdout = None;
            }
        } else {
            // Handle external commands
            let mut cmd = Command::new(&command[0]);
            cmd.args(&command[1..]);

            // Set PATH environment variable
            if let Ok(path) = env::var("PATH") {
                cmd.env("PATH", path);
            }

            // Set stdin based on previous command output
            if let Some(stdout) = prev_stdout.take() {
                cmd.stdin(Stdio::from(stdout));
            } else if prev_data.is_some() {
                cmd.stdin(Stdio::piped());
            }

            if is_last {
                match &command_set.stdout {
                    None => {
                        cmd.stdout(Stdio::inherit());
                    }
                    Some(file) => {
                        match OpenOptions::new()
                            .create(true)
                            .append(command_set.stdout_append)
                            .write(true)
                            .open(file)
                        {
                            Ok(f) => {
                                cmd.stdout(f);
                            }
                            Err(_) => {
                                println!("No such file or directory");
                                enable_raw_mode().unwrap();
                                return;
                            }
                        }
                    }
                }
                match &command_set.stderr {
                    None => {
                        cmd.stderr(Stdio::inherit());
                    }
                    Some(file) => {
                        match OpenOptions::new()
                            .create(true)
                            .append(command_set.stderr_append)
                            .write(true)
                            .open(file)
                        {
                            Ok(f) => {
                                cmd.stderr(f);
                            }
                            Err(_) => {
                                println!("No such file or directory");
                                enable_raw_mode().unwrap();
                                return;
                            }
                        }
                    }
                }
            } else {
                cmd.stdout(Stdio::piped());
            }

            unsafe {
                // we do this because we need to execute a bit of code
                // before the process starts to reenable ctrl-z.
                cmd.pre_exec(|| {
                    nix::sys::signal::signal(
                        nix::sys::signal::Signal::SIGTSTP,
                        nix::sys::signal::SigHandler::SigDfl,
                    )
                    .map(|_| ())
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
                });
            }

            let mut child = cmd.spawn().expect("failed to spawn command");

            // Write buffered data from builtin to child's stdin
            if let Some(data) = prev_data.take() {
                if let Some(mut stdin) = child.stdin.take() {
                    use std::io::Write;
                    stdin.write_all(&data).unwrap_or_default();
                    drop(stdin); // Close stdin so the child knows no more data is coming
                }
            }

            if !is_last {
                prev_stdout = child.stdout.take();
            }

            children.push((child, command.join(" ")));
        }
    }

    // Wait for all children
    for (child, cmd_str) in children {
        loop {
            let pid = Pid::from_raw(child.id() as i32);
             match waitpid(pid, Some(WaitPidFlag::WUNTRACED)) {
                Ok(WaitStatus::Exited(_, _)) | Ok(WaitStatus::Signaled(_, _, _)) => {
                    break;
                }
                Ok(WaitStatus::Stopped(_, _)) => {
                    // Child stopped! Add to jobs.
                    let id = jobs.add(pid, cmd_str.clone(), JobStatus::Stopped);
                    println!("\r\n[{}] Stopped {}", id, cmd_str);
                    break;
                }
                Ok(WaitStatus::Continued(_)) => {
                }
                Err(_) => {
                     // Wait failed, maybe child is already gone or some other error
                     break;
                }
                _ => {}
            }
        }
    }

    enable_raw_mode().unwrap();
}

fn print_grid(items: &[&str]) {
    let (w, _) = crossterm::terminal::size().unwrap_or((80, 24));
    let max_len = items.iter().map(|s| s.len()).max().unwrap_or(0);
    let col_width = max_len + 2;
    let num_cols = std::cmp::max(1, (w as usize) / col_width);
    let num_rows = (items.len() + num_cols - 1) / num_cols;

    print!("\r\n");

    for row in 0..num_rows {
        for col in 0..num_cols {
            let idx = row * num_cols + col;
            if idx < items.iter().len() {
                print!("{:<width$}", items[idx], width = col_width);
            }
        }
        print!("\r\n");
    }
}
