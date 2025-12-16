mod history;
mod autocomplete;

use std::{collections::HashSet, env, fs, process::{Command, Stdio, exit}};
#[allow(unused_imports)]
use std::io::{self, Write};
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent},
    terminal::{disable_raw_mode, enable_raw_mode},
};

use crate::{autocomplete::Autocomplete, history::History};

fn main() -> io::Result<()> {

    let autocomplete = Autocomplete::new();

    let mut found_executables: HashSet<String>;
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




fn tokenize(input: &str) -> (Vec<Vec<String>>, Option<String>) {
    let trimmed = input.trim();

    let mut chars = trimmed.chars().peekable();

    enum State {
        Unquoted,
        Single,
        Double,
        Redirection
    }

    let mut state = State::Unquoted;
    let mut args = Vec::new();
    let mut current_arg = String::new();
    let mut cmds: Vec<Vec<String>> = Vec::new();
    let mut output_file: Option<String> = None;

    while let Some(ch) = chars.next() {
        match state {
            State::Unquoted => {
                match ch {
                    // TODO - JANKY make this better.
                    '1' => {
                        if current_arg.is_empty() {
                            if let Some(&next_ch) = chars.peek() {
                                if next_ch != '>' {
                                    current_arg.push(ch);
                                }
                            }
                        } else {
                            current_arg.push(ch);
                        } 
                    },
                    '>' => {
                        state = State::Redirection;
                        if !current_arg.is_empty() {
                            args.push(current_arg.clone());
                            current_arg.clear();
                        }
                        if !args.is_empty() {
                            cmds.push(args.clone());
                            args.clear();
                        }
                    },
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
            },
            State::Redirection => {
                let mut file = String::new();
                file.push(ch);
                while let Some(ch) = chars.next() {
                    file.push(ch);
                }
                output_file = Some(file.trim().to_string());
                break;
            }
        }
    }
    if !current_arg.is_empty() {
        args.push(current_arg);
        cmds.push(args);
    }
    return (cmds, output_file); 
}

fn execute_builtin(command: &Vec<&str>, history: &mut history::History, autocomplete: &autocomplete::Autocomplete) -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::new();

    if command.is_empty() {
        return buf;
    }

    match command[0] {
        "exit" => {
            history.append();
            disable_raw_mode().unwrap();
            exit(0);
        },
        "echo" => {
            writeln!(buf, "{}", command[1..].join(" ")).unwrap_or_default();
        },
        "type" => {
            for item in command[1..].iter() {
                match autocomplete.get_path(item) {
                    None => {
                        writeln!(buf, "{}: not found", item).unwrap_or_default();
                    },
                    Some(path) => {
                        if path.is_empty() {
                            writeln!(buf, "{} is a shell builtin", item).unwrap_or_default();
                        } else {
                            writeln!(buf, "{} is {}", item, path).unwrap_or_default();
                        }
                    },
                }
            }
        },
        "pwd" => {
            let pwd = env::current_dir().unwrap_or_default();
            writeln!(buf, "{}", pwd.display()).unwrap_or_default();
        },
        "cd" => {
            if command.len() == 2 {
                let mut path = command[1].to_string();
                if command[1] == "~" {
                        path = env::var("HOME").unwrap_or_default();
                }
                match env::set_current_dir(&path) {
                    Ok(_) => {},
                    Err(_) => {
                        writeln!(buf, "cd: {}: No such file or directory", path).unwrap_or_default();
                    },
                }
            } else {
                writeln!(buf, "incorrect usage of cd").unwrap_or_default();
            }
        },
        "history" => {
            match command.len() {
                1 => {
                    history.show(&mut buf);
                    // io::stdout().flush().unwrap_or_default();
                },
                2 => {
                    match command[1].parse::<usize>() {
                        Ok(val) => {
                            history.show_n(val, &mut buf);
                            // io::stdout().flush().unwrap_or_default();
                        }
                        ,
                        Err(_) => {
                            write!(buf, "incorrect usage of history\r\n").unwrap_or_default();
                            // io::stdout().flush().unwrap_or_default();
                        }
                    }
                },
                3 => {
                    match command[1] {
                        "-r" => {
                            history.read_file(command[2]);
                        },
                        "-w" => {
                            history.write_file(command[2]);
                        },
                        "-a" => {
                            history.append_file(command[2]);
                        }
                        _ => {
                            write!(buf, "incorrect usage of history\r\n").unwrap_or_default();
                        },
                    }
                },
                _ => {
                    write!(buf, "incorrect usage of history\r\n").unwrap_or_default();
                }
            }
        },
        _ => {},
    } 

    return buf;
}

fn handle_command(command: &str, history: &mut history::History, autocomplete: &autocomplete::Autocomplete) {
    let (cmds, out_file) = tokenize(&command);

    process_commands(cmds, &out_file, history, autocomplete);
}



fn process_commands(cmds: Vec<Vec<String>>, out_file: &Option<String>, history: &mut history::History, autocomplete: &autocomplete::Autocomplete) {
    disable_raw_mode().unwrap();

    let num_cmds = cmds.len();
    let mut prev_stdout: Option<std::process::ChildStdout> = None;
    let mut prev_data: Option<Vec<u8>> = None;
    let mut children: Vec<std::process::Child> = Vec::new();

    for (idx, command) in cmds.iter().enumerate() {
        if command.is_empty() {
            continue;
        }

        if autocomplete.get_path(command[0].as_str()).is_none() {
            println!("{}: command not found", command[0]);
            enable_raw_mode().unwrap();
            return;
        }

        let is_last = idx == num_cmds - 1;

        if autocomplete.is_builtin(&command[0]) {
            // Handle builtin commands
            let parts_refs: Vec<&str> = command.iter().map(|s| s.as_str()).collect();
            let output = execute_builtin(&parts_refs, history, autocomplete);

            if is_last {
                match out_file {
                    None => {
                        io::stdout().write_all(&output).unwrap_or_default();
                    },
                    Some(file) => {
                        match fs::File::create(file) {
                            Ok(f) => {
                                let mut writer = io::BufWriter::new(f);
                                writer.write_all(&output).unwrap_or_default();
                            },
                            Err(_) => {
                                println!("No such file or directory");
                                enable_raw_mode().unwrap();
                                return;
                            },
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
                match out_file {
                    None => {
                        cmd.stdout(Stdio::inherit());
                    },
                    Some(file) => {
                        match fs::File::create(file) {
                            Ok(f) => {
                                cmd.stdout(f);
                            },
                            Err(_) => {
                                println!("No such file or directory");
                                enable_raw_mode().unwrap();
                                return;
                            },
                        }
                    }
                }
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
