use std::io::{self, Write};

use rscript::builtins;
use rscript::env::Env;
use rscript::eval;
use rscript::parser;

fn main() {
    let args: Vec<String> = std::env::args().collect();

    let mut env = Env::new();
    builtins::register(&mut env);

    match args.len() {
        1 => repl(&mut env),
        2 => {
            if args[1] == "-h" || args[1] == "--help" {
                println!("Usage: rscript [file.rsc | -e \"expr\"]");
            } else {
                run_file(&args[1], &mut env);
            }
        }
        3 => {
            if args[1] == "-e" {
                run_string(&args[2], &mut env);
            } else {
                eprintln!("Usage: rscript [file.rsc | -e \"expr\"]");
                std::process::exit(1);
            }
        }
        _ => {
            eprintln!("Usage: rscript [file.rsc | -e \"expr\"]");
            std::process::exit(1);
        }
    }
}

fn run_string(input: &str, env: &mut Env) {
    match parser::parse_program(input) {
        Ok((remaining, expr)) => {
            if !remaining.trim().is_empty() {
                eprintln!("parse error: unexpected '{}'", remaining.trim());
                std::process::exit(1);
            }
            match eval::eval(&expr, env) {
                Ok(val) => {
                    if !matches!(val, rscript::value::Value::Nil) {
                        println!("{}", val);
                    }
                }
                Err(e) => {
                    eprintln!("error: {}", e);
                    std::process::exit(1);
                }
            }
        }
        Err(e) => {
            eprintln!("parse error: {}", e);
            std::process::exit(1);
        }
    }
}

fn run_file(path: &str, env: &mut Env) {
    let source = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error reading {}: {}", path, e);
            std::process::exit(1);
        }
    };
    run_string(&source, env);
}

fn repl(env: &mut Env) {
    println!("rscript v0.1.0 — type an expression or :q to quit");
    loop {
        print!(">> ");
        io::stdout().flush().ok();

        let mut line = String::new();
        match io::stdin().read_line(&mut line) {
            Ok(0) => break, // EOF
            Ok(_) => {}
            Err(e) => {
                eprintln!("read error: {}", e);
                break;
            }
        }

        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line == ":q" || line == ":quit" {
            break;
        }

        match parser::parse_program(line) {
            Ok((remaining, expr)) => {
                if !remaining.trim().is_empty() {
                    eprintln!("parse error: unexpected '{}'", remaining.trim());
                    continue;
                }
                match eval::eval(&expr, env) {
                    Ok(val) => {
                        if !matches!(val, rscript::value::Value::Nil) {
                            println!("{}", val);
                        }
                    }
                    Err(e) => eprintln!("error: {}", e),
                }
            }
            Err(e) => eprintln!("parse error: {}", e),
        }
    }
}
