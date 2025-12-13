#[allow(unused_imports)]
use std::io::{self, Write};

fn main() {
    // TODO: Uncomment the code below to pass the first stage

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
            "exit" => return,

            "echo" => println!("{}", parts[1..].join(" ")),

            _ => println!("{}: command not found", parts[0])
        }
    }
}
