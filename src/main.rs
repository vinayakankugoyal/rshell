use std::{collections::HashSet, env, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};
#[allow(unused_imports)]
use std::io::{self, Write};

fn main() -> io::Result<()> {
    // TODO: Uncomment the code below to pass the first stage

    let builtins = HashSet::from(["echo", "exit", "type", "pwd", "cd"]);

    loop {
        print!("$ ");
        io::stdout().flush().unwrap();

        let mut command = String::new();
        io::stdin().read_line(&mut command).unwrap();

        let trimmed_command = command.trim();

        let parts: Vec<&str> = trimmed_command.split(" ").collect();

        if parts.len() == 0 {
            continue;
        }

        match parts[0] {
            "exit" => return Ok(()),

            "echo" => println!("{}", parts[1..].join(" ")),

            "type" => {
                for item in parts[1..].iter() {
                    if builtins.contains(item) {
                        println!("{} is a shell builtin", item);
                        continue;
                    }

                    match search_path(&item) {
                        None => println!("{}: not found", item),
                        Some(path) => println!("{} is {}", item, path.display())
                    }
                }
            },

            "pwd" => {
                let pwd = env::current_dir()?;
                println!("{}", pwd.display());
            },

            "cd" => {
                if parts.len() == 2 {
                    match env::set_current_dir(parts[1]) {
                        Ok(_) => {},
                        Err(_) => {
                            println!("cd: {}: No such file or directory", parts[1]);
                        },
                    }
                } else {
                    println!("incorrect usage of cd")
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