use std::{env, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};
#[allow(unused_imports)]
use std::io::{self, Write};

fn main() -> io::Result<()> {

    let mut history: Vec<String> = Vec::new();

    loop {
        print!("$ ");
        io::stdout().flush().unwrap();

        let mut command = String::new();
        io::stdin().read_line(&mut command)?;

        let trimmed_command = command.trim();

        history.push(trimmed_command.to_string());

        let parts: Vec<&str> = trimmed_command.split(" ").collect();

        if parts.len() == 0 {
            continue;
        }


        match parts[0] {
            "exit" => return Ok(()),

            "echo" => println!("{}", parts[1..].join(" ")),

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
                let pwd = env::current_dir()?;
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
                    println!("incorrect usage of cd")
                }
            },

            "history" => {
                match parts.len() {
                    1 => {
                        for (i, h) in history.iter().enumerate() {
                            println!("{} {}", i, h)
                        }   
                    },
                    2 => {
                        match parts[1].parse::<usize>() {
                            Ok(val) => {
                                if val > history.len() {
                                    for (i, h) in history.iter().enumerate() {
                                        println!("{} {}", i, h)
                                    }
                                } else {
                                    let start_idx = history.len() - val;
                                    for i in start_idx..history.len() {
                                        println!("{} {}", i, history[i])
                                    }
                                }
                            }
                            ,
                            Err(_) => {
                                println!("incorrect usage of history")
                            }
                        }
                    },
                    _ => {},
                }
            },

            _ => {
                match search_path(parts[0]) {
                    None => println!("{}: command not found", parts[0]),
                    Some(_) => {

                        let mut cmd = Command::new(parts[0]);

                        for param in parts[1..].iter() {
                            cmd.arg(param);
                        }

                        if let Ok(path) = env::var("PATH") {
                            cmd.env("PATH", path);
                        }

                        let op = cmd.output()?;

                        io::stdout().write_all(&op.stdout)?;
                        io::stderr().write_all(&op.stderr)?;
                    },
                }
            },
        }
    }
}


fn search_path(executable: &str) -> Option<PathBuf> {

    let path = env::var("PATH").unwrap_or_default();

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