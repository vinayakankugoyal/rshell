mod history;
mod autocomplete;

use std::{collections::HashSet, env, process::{Command, Stdio, exit}};
#[allow(unused_imports)]
use std::io::{self, Write};
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent},
    terminal::{disable_raw_mode, enable_raw_mode},
};

use crate::{autocomplete::Autocomplete, history::History};

fn main() -> io::Result<()> {

    let autocomplete = Autocomplete::new();

    let mut found_executables: HashSet<String> = HashSet::new();
    let mut in_multi_found_view = false;

    let mut command = String::new();

    let mut history = History::new();

    enable_raw_mode()?;

    print!("$ ");
    io::stdout().flush()?;

    loop {

        let event = event::read()?;

        match event {
            Event::Key(KeyEvent { code, ..}) => match code {
                KeyCode::Enter | KeyCode::Char('j') => {
                    print!("\r\n");
                    io::stdout().flush()?;
                    history.push(&command);
                    handle_command(&command, &mut history, &autocomplete);
                    command.clear();
                    print!("\r$ ");
                    io::stdout().flush()?;
                    history.reset_history_arrow();
                }
                KeyCode::Char(c) => {
                    command.push(c);
                    print!("{}", c);
                    io::stdout().flush()?;
                },
                KeyCode::Backspace => {
                    if !command.is_empty() {
                        command.pop();
                        print!("\x08 \x08");
                        io::stdout().flush()?;
                    }
                },
                KeyCode::Down => {
                    match history.move_down() {
                        None => {},
                        Some(historic_command) => {
                            print!("\r\x1b[K");
                            print!("$ {}", historic_command);
                            command = historic_command;
                            io::stdout().flush()?;
                        }
                    }
                },
                KeyCode::Up => {
                    match history.move_up() {
                        None => {},
                        Some(historic_command) => {
                            print!("\r\x1b[K");
                            print!("$ {}", historic_command);
                            io::stdout().flush()?;
                            command = historic_command;
                        }
                    }
                },
                KeyCode::Tab => {
                    found_executables = autocomplete.match_command(&command);

                    if found_executables.is_empty() {
                        io::stdout().write_all(b"\x07")?;
                        io::stdout().flush()?;
                        continue;
                    }

                    if found_executables.len() == 1 {
                        let options : Vec<&str> = found_executables.iter().map(|s| s.as_str()).collect();
                        command = options.join("") + " ";
                        print!("\r\x1b[K");
                        print!("$ {}", command);
                        io::stdout().flush()?;
                        found_executables.clear();
                    } else {
                        if !in_multi_found_view {
                            io::stdout().write_all(b"\x07")?;
                            io::stdout().flush()?;
                            in_multi_found_view = true;
                            continue;
                        } else {
                            let mut options : Vec<&str> = found_executables.iter().map(|s| s.as_str()).collect();
                            options.sort();
                            print!("\r\n{}", options.join("  "));
                            print!("\r\n$ {}", command);
                            io::stdout().flush()?;
                            found_executables.clear();
                            in_multi_found_view = false;
                        }
                    }
                },

                _ => {},

            }
            _ => {},
        }
    }
}

fn tokenize(input: &str) -> Vec<Vec<String>> {
    let trimmed = input.trim();

    let mut chars = trimmed.chars().peekable();

    enum State {
        Unquoted,
        Single,
        Double
    }

    let mut state = State::Unquoted;
    let mut args = Vec::new();
    let mut current_arg = String::new();
    let mut cmds: Vec<Vec<String>> = Vec::new();

    while let Some(ch) = chars.next() {
        match state {
            State::Unquoted => {
                match ch {
                    '\'' => { state = State::Single;},
                    '"' => { state = State::Double;},
                    '\\' => {
                        if let Some(next_char) = chars.next() {
                            current_arg.push(next_char);
                        }
                    }
                    ' ' => {
                        if !current_arg.is_empty() {
                            args.push(current_arg.clone());
                            current_arg.clear();
                        }
                    },
                    '|' => {
                        if !current_arg.is_empty() {
                            args.push(current_arg.clone());
                            current_arg.clear();
                        }
                        if !args.is_empty() {
                            cmds.push(args.clone());
                            args.clear();
                        }
                    },
                    _ => {current_arg.push(ch);}
                }
            },
            State::Single => {
                match ch {
                    '\'' => { state = State::Unquoted; },
                    _ => {current_arg.push(ch);},
                }
            },
            State::Double => {
                match ch {
                    '"' => { state = State::Unquoted; },
                    '\\' => {
                        if let Some(&next_char) = chars.peek() {
                            if next_char == '"' || next_char == '\\' {
                                chars.next();
                                current_arg.push(next_char);
                            } else {
                                current_arg.push(ch);
                            }
                        } else {
                            current_arg.push(ch);
                        }
                    },
                    _ => { current_arg.push(ch);},
                }
            }
        }
    }
    if !current_arg.is_empty() {
        args.push(current_arg);
        cmds.push(args);
    }
    return cmds; 
}

fn handle_command(command: &str, history: &mut history::History, autocomplete: &autocomplete::Autocomplete) {
    let cmds = tokenize(&command);

    if cmds.len() > 1 {
        process_piped_command(cmds, history, autocomplete);
        return;
    }

    let parts = &cmds[0];

    match parts[0].as_str() {
        "exit" => {
            history.append();
            disable_raw_mode().unwrap();
            exit(0)
        },

        "echo" => {
            println!("{}", parts[1..].join(" "));
        },

        "type" => {
            for item in parts[1..].iter() {
                match autocomplete.get_path(item) {
                    None => println!("{}: not found", item),

                    Some(path) => {
                        match path.len() {
                            0 => println!("{} is a shell builtin", item),
                            _ => println!("{} is {}", item, path)
                        }
                    },
                }
            }
        },

        "pwd" => {
            let pwd = env::current_dir().unwrap_or_default();
            println!("{}", pwd.display());
        },

        "cd" => {
            if parts.len() == 2 {
                let mut path = parts[1].to_string();
                if parts[1] == "~" {
                        path = env::var("HOME").unwrap_or_default();
                }
                match env::set_current_dir(&path) {
                    Ok(_) => {},
                    Err(_) => {
                        println!("cd: {}: No such file or directory", path);
                    },
                }
            } else {
                println!("incorrect usage of cd");
            }
        },

        "history" => {
            match parts.len() {
                1 => {
                    history.show();
                    io::stdout().flush().unwrap_or_default();
                },
                2 => {
                    match parts[1].parse::<usize>() {
                        Ok(val) => {
                            history.show_n(val);
                            io::stdout().flush().unwrap_or_default();
                        }
                        ,
                        Err(_) => {
                            print!("incorrect usage of history\r\n");
                            io::stdout().flush().unwrap_or_default();
                        }
                    }
                },
                3 => {
                    match parts[1].as_str() {
                        "-r" => {
                            history.read_file(parts[2].as_str());
                        },
                        "-w" => {
                            history.write_file(parts[2].as_str());
                        },
                        "-a" => {
                            history.append_file(parts[2].as_str());
                        }
                        _ => {},
                    }
                },
                _ => {
                },
            }
        },

        _ => {
            match autocomplete.get_path(parts[0].as_str()) {
                None => {
                    println!("{}: command not found", parts[0]);
                },
                Some(_) => {
                    disable_raw_mode().unwrap();

                    let mut cmd = Command::new(parts[0].as_str());

                    cmd.args(&parts[1..]);

                    if let Ok(path) = env::var("PATH") {
                        cmd.env("PATH", path);
                    }

                    // Inherit stdout/stderr so output streams in real-time
                    cmd.stdout(Stdio::inherit());
                    cmd.stderr(Stdio::inherit());

                    match cmd.spawn() {
                        Ok(mut child) => {
                            child.wait().unwrap_or_default();
                        },
                        Err(_) => {
                        }
                    }

                    enable_raw_mode().unwrap();

                },
            }
        },
    }
}


fn execute_builtin_for_pipe(parts: &[&str], history: &mut history::History, autocomplete: &autocomplete::Autocomplete) -> Vec<u8> {
    let mut output = Vec::new();

    match parts[0] {
        "echo" => {
            let text = format!("{}\n", parts[1..].join(" "));
            output.extend_from_slice(text.as_bytes());
        },
        "pwd" => {
            let pwd = env::current_dir().unwrap_or_default();
            let text = format!("{}\n", pwd.display());
            output.extend_from_slice(text.as_bytes());
        },
        "type" => {
            for item in parts[1..].iter() {
                match autocomplete.get_path(item) {
                    None => {
                        let text = format!("{}: not found\n", item);
                        output.extend_from_slice(text.as_bytes());
                    },
                    Some(path) => {
                        let text = if path.is_empty() {
                            format!("{} is a shell builtin\n", item)
                        } else {
                            format!("{} is {}\n", item, path)
                        };
                        output.extend_from_slice(text.as_bytes());
                    },
                }
            }
        },
        "history" => {
            match parts.len() {
                1 => {
                    history.show();
                },
                2 => {
                    match parts[1].parse::<usize>() {
                        Ok(val) => {
                            history.show_n(val);
                        },
                        Err(_) => {
                            let text = "incorrect usage of history\n";
                            output.extend_from_slice(text.as_bytes());
                        }
                    }
                },
                _ => {},
            }
        },
        _ => {},
    }

    output
}

fn process_piped_command(cmds: Vec<Vec<String>>, history: &mut history::History, autocomplete: &autocomplete::Autocomplete) {
    disable_raw_mode().unwrap();

    let num_cmds = cmds.len();
    let mut prev_stdout: Option<std::process::ChildStdout> = None;
    let mut prev_data: Option<Vec<u8>> = None;
    let mut children = Vec::new();

    for (idx, command) in cmds.iter().enumerate() {
        if command.is_empty() {
            continue;
        }

        let is_last = idx == num_cmds - 1;
        let is_builtin = matches!(command[0].as_str(), "echo" | "pwd" | "type" | "history");

        if is_builtin {
            // Handle builtin commands
            let parts_refs: Vec<&str> = command.iter().map(|s| s.as_str()).collect();
            let output = execute_builtin_for_pipe(&parts_refs, history, autocomplete);

            if is_last {
                io::stdout().write_all(&output).unwrap_or_default();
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
                cmd.stdout(Stdio::inherit());
            } else {
                cmd.stdout(Stdio::piped());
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

            children.push(child);
        }
    }

    // Wait for all children
    for mut child in children {
        child.wait().unwrap_or_default();
    }

    enable_raw_mode().unwrap();
}
