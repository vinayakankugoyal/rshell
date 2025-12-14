use std::{collections::HashSet, env, fs::{File, OpenOptions}, io::{BufRead, BufReader, BufWriter}, os::unix::{fs::PermissionsExt}, path::PathBuf, process::{Child, Command, Stdio, exit}};
#[allow(unused_imports)]
use std::io::{self, Write};
use crossterm::{
    event::{self, Event, KeyCode, KeyEvent},
    terminal::{disable_raw_mode, enable_raw_mode},
};

fn main() -> io::Result<()> {

    let executables = known_executables();
    let mut found_executables: HashSet<String> = HashSet::new();
    let mut in_multi_found_view = false;


    let mut hidx: Option<usize> = None;
    let mut history: Vec<String> = Vec::new();
    let mut command = String::new();

    load_history(&mut history);
    let mut history_append_idx: Option<usize> = Some(history.len());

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
                    history.push(command.clone());
                    handle_command(command.clone(), &mut history, &mut history_append_idx);
                    command.clear();
                    print!("\r$ ");
                    io::stdout().flush()?;
                    hidx = None;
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
                    if history.is_empty() {
                        continue;
                    }

                    if hidx == None {
                        continue;
                    }

                    if let Some(val) = hidx {
                        if val < history.len() - 1 {
                            // Move to next (more recent) history item
                            print!("\r\x1b[K");
                            print!("$ {}", history[val + 1]);
                            io::stdout().flush()?;
                            command = history[val + 1].clone();
                            hidx = Some(val + 1);
                        } else {
                            // Reached the end of history, clear to empty line
                            print!("\r\x1b[K");
                            print!("$ ");
                            io::stdout().flush()?;
                            command.clear();
                            hidx = None;
                        }
                    }
                },
                KeyCode::Up => {
                    if history.is_empty() {
                        continue;
                    }

                    if hidx == None {
                        let idx = history.len() - 1;
                        hidx = Some(idx);
                        let historic_command = history[idx].clone();
                        print!("\r\x1b[K");
                        print!("$ {}", historic_command);
                        io::stdout().flush()?;
                        command = historic_command;
                    } else if let Some(prev_idx) = hidx {
                        if prev_idx > 0 {
                            let idx = prev_idx - 1;
                            hidx = Some(idx);
                            print!("\r\x1b[K");
                            print!("$ {}", history[idx]);
                            io::stdout().flush()?;
                            command = history[idx].clone();
                        }
                    }
                },
                KeyCode::Tab => {
                    let builtins = vec!["echo", "exit", "type", "pwd", "cd", "history"];
                    for b in builtins {
                        if b.starts_with(&command) {
                            // command = b.to_string() + " ";
                            // print!("\r\x1b[K");
                            // print!("$ {}", command);
                            // io::stdout().flush()?;
                            found_executables.insert(b.to_string());
                            // break;
                        }
                    }

                    for exec in executables.iter() {
                        if exec.starts_with(&command) {
                            // command = exec.clone() + " ";
                            // print!("\r\x1b[K");
                            // print!("$ {}", command);
                            // io::stdout().flush()?;
                            found_executables.insert(exec.clone());
                            // break;
                        }
                    }

                    if found_executables.is_empty() {
                        io::stdout().write_all(b"\x07")?;
                        io::stdout().flush()?;
                        continue;
                    }

                    if found_executables.len() == 1 {
                        let options : Vec<String> = found_executables.iter().cloned().collect();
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
                            let mut options : Vec<String> = found_executables.iter().cloned().collect();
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


fn handle_command(command: String, history: &mut Vec<String>, history_idx: &mut Option<usize>) {
    let trimmed_command: &str = command.trim();
    let parts: Vec<&str> = trimmed_command.split(" ").collect();
    if parts.len() == 0 {
        return;
    }

    if trimmed_command.contains("|") {
        process_piped_command(trimmed_command.to_string());
        return;
    }


    match parts[0] {
        "exit" => {
            save_history(history, history_idx);
            disable_raw_mode().unwrap();
            exit(0)
        },

        "echo" => {
            println!("{}", parts[1..].join(" "));
        },

        "type" => {
            for item in parts[1..].iter() {
                match *item {
                    "echo" | "exit" | "type" | "pwd" | "cd" | "history" => println!("{} is a shell builtin", item),
                    _ =>  {
                        match search_path(&item) {
                            None => println!("{}: not found", item),
                            Some(path) => println!("{} is {}", item, path.display())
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
                    for (i, h) in history.iter().enumerate() {
                        print!("{} {}\r\n", i, h);
                    }
                    io::stdout().flush().unwrap_or_default();
                },
                2 => {
                    match parts[1].parse::<usize>() {
                        Ok(val) => {
                            if val > history.len() {
                                for (i, h) in history.iter().enumerate() {
                                    print!("{} {}\r\n", i, h);
                                }
                            } else {
                                let start_idx = history.len() - val;
                                for i in start_idx..history.len() {
                                    print!("{} {}\r\n", i, history[i]);
                                }
                            }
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
                    match parts[1] {
                        "-r" => {
                            if let Ok(file )= File::open(parts[2]) {
                                let file_reader = BufReader::new(file);
                                for line in file_reader.lines() {
                                    let line = line.unwrap_or_default();
                                    if line.is_empty() {
                                        break;
                                    }
                        
                                    history.push(line);
                                }
                            }
                        },
                        "-w" => {
                            if let Ok(file) = File::create(parts[2]) {
                                let mut writer = BufWriter::new(file);
                                for h in history.iter() {
                                    writeln!(writer, "{}", h).unwrap();
                                }
                                writer.flush().unwrap();
                            }
                        },
                        "-a" => {
                            match history_idx {
                                None => {
                                    if let Ok(file )= OpenOptions::new().append(true).open(parts[2]) {  
                                        let mut writer = BufWriter::new(file);
                                        for h in &history[..] {
                                            writeln!(writer, "{}", h).unwrap();
                                        }
                                        writer.flush().unwrap();
                                        *history_idx = Some(history.len());
                                    }
                                },
                                Some(idx) => {
                                    if history.len() == *idx {
                                        return;
                                    }
                                    if let Ok(file )= OpenOptions::new().append(true).open(parts[2]) {  
                                        let mut writer = BufWriter::new(file);
                                        for h in &history[*idx..] {
                                            writeln!(writer, "{}", h).unwrap();
                                        }
                                        writer.flush().unwrap();
                                        *history_idx = Some(history.len());
                                    }
                                },
                                
                            }
                            
                        }
                        _ => {},
                    }
                    
                },
                _ => {
                },
            }
        },

        _ => {
            match search_path(parts[0]) {
                None => {
                    println!("{}: command not found", parts[0]);
                },
                Some(_) => {
                    disable_raw_mode().unwrap();

                    let mut cmd = Command::new(parts[0]);

                    cmd.args(&parts[1..]);
                    
                    if let Ok(path) = env::var("PATH") {
                        cmd.env("PATH", path);
                    }

                    match cmd.output() {
                        Ok(op) => {
                            io::stdout().write_all(&op.stdout).unwrap_or_default();
                            io::stderr().write_all(&op.stderr).unwrap_or_default();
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


fn process_piped_command(commands: String) {
    disable_raw_mode().unwrap();

    let cmds: Vec<&str> = commands.split("|").collect();
    let num_cmds = cmds.len();
    let mut prev_cmd: Option<Child> = None;

    for (idx, command) in cmds.iter().enumerate() {
        let trimmed = command.trim();
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }

        let is_last = idx == num_cmds - 1;

        match prev_cmd {
            None => {
                let cmd = Command::new(parts[0])
                    .args(&parts[1..])
                    .stdout(if is_last { Stdio::inherit() } else { Stdio::piped() })
                    .spawn()
                    .expect("failed");
                prev_cmd = Some(cmd);
            },
            Some(mut output) => {
                let cmd = Command::new(parts[0])
                    .args(&parts[1..])
                    .stdin(output.stdout.take().unwrap())
                    .stdout(if is_last { Stdio::inherit() } else { Stdio::piped() })
                    .spawn()
                    .expect("failed");
                prev_cmd = Some(cmd);
            },
        }
    }

    if let Some(mut output) = prev_cmd {
        output.wait().unwrap_or_default();
    }

    enable_raw_mode().unwrap();
}

fn load_history(history: &mut Vec<String>) {
    match env::var("HISTFILE") {
        Ok(hist_file) => {
            if let Ok(file )= File::open(hist_file) {
                let file_reader = BufReader::new(file);
                for line in file_reader.lines() {
                    let line = line.unwrap_or_default();
                    if line.is_empty() {
                        break;
                    }
                                        
                    history.push(line);
                }
            }
        },
        Err(_) => {},
    }
}

fn save_history(history: &mut Vec<String>, history_idx: &mut Option<usize>) {
    match history_idx {
        None => {},
        Some(idx) => {
            match env::var("HISTFILE") {
                Ok(hist_file) => {
                    if let Ok(file )= OpenOptions::new().append(true).open(hist_file) { 
                        let mut writer = BufWriter::new(file);
                        for h in &history[*idx..] {
                            writeln!(writer, "{}", h).unwrap();
                        }
                        writer.flush().unwrap();
                    }
                },
                Err(_) => {},
            }
        }
    }
    
}

fn known_executables() -> Vec<String> {

    let mut executables: Vec<String> = Vec::new();

    let path: String = env::var("PATH").unwrap_or_default();

    for dir in env::split_paths(&path) {
        if let Ok(entries) = dir.read_dir() {
            for entry in entries {
                if let Ok(entry) = entry {
                    if let Ok(metadata) = entry.metadata() {
                        if !metadata.is_file() {
                            continue;
                        }

                        if metadata.permissions().mode() & 0o100 == 0 {
                            continue;
                        }

                        executables.push(entry.file_name().to_string_lossy().to_string());
                    }
                }
            }
        }

    }
    return executables;
}

fn search_path(executable: &str) -> Option<PathBuf> {

    let path: String = env::var("PATH").unwrap_or_default();

    for mut dir in env::split_paths(&path) {
        dir.push(executable);

        if let Ok(metadata) = dir.metadata() {
            if !metadata.is_file() {
                continue;
            }

            if metadata.permissions().mode() & 0o100 == 0 {
                continue;
            }

            return Some(dir)

        }
    }
    return None
}