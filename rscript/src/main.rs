use std::{
    env, fs,
    io::{self, Write},
    process,
};

use rscript::{Env, Value};

const USAGE: &str = "Usage: rscript [file.rsc | -e \"expr\"]";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let env = rscript::global_env();

    match args.as_slice() {
        [] => repl(&env),
        ["-h" | "--help"] => println!("{USAGE}"),
        ["-e", source] => run_or_exit(source, &env),
        [path] => match fs::read_to_string(path) {
            Ok(source) => run_or_exit(&source, &env),
            Err(e) => {
                eprintln!("error reading {path}: {e}");
                process::exit(1);
            }
        },
        _ => {
            eprintln!("{USAGE}");
            process::exit(1);
        }
    }
}

/// Runs `source` and prints its value; returns whether it succeeded.
fn run_and_print(source: &str, env: &Env) -> bool {
    match rscript::run(source, env) {
        Ok(Value::Nil) => true,
        Ok(value) => {
            println!("{}", rscript::show(&value));
            true
        }
        Err(e) => {
            eprintln!("{e}");
            false
        }
    }
}

fn run_or_exit(source: &str, env: &Env) {
    if !run_and_print(source, env) {
        process::exit(1);
    }
}

fn repl(env: &Env) {
    println!("rscript v0.1.0 — type an expression or :q to quit");
    let mut line = String::new();
    loop {
        print!(">> ");
        io::stdout().flush().ok();

        line.clear();
        match io::stdin().read_line(&mut line) {
            Ok(0) => break, // EOF
            Ok(_) => {}
            Err(e) => {
                eprintln!("read error: {e}");
                break;
            }
        }

        match line.trim() {
            "" => {}
            ":q" | ":quit" => break,
            source => {
                run_and_print(source, env);
            }
        }
    }
}
