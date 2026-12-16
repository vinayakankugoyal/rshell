//! Runs the rshell binary the ways other programs do: `-c`, script files and
//! piped stdin.

use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Output, Stdio},
};

fn rshell(args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rshell"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("rshell runs");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

/// stdout, stderr and exit status.
fn run(args: &[&str], stdin: &str) -> (String, String, i32) {
    let output = rshell(args, stdin);
    (
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
        output.status.code().expect("exited normally"),
    )
}

/// A file named `name` in a fresh directory for this test, holding `contents`.
fn script(name: &str, contents: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rshell-cli-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, contents).unwrap();
    path
}

#[test]
fn dash_c_runs_command_lines() {
    assert_eq!(
        run(&["-c", "echo hi there"], ""),
        ("hi there\n".into(), "".into(), 0)
    );
    assert_eq!(run(&["-c", "printf 'a\\nb\\n' | wc -l"], "").0.trim(), "2");
}

#[test]
fn dash_c_exits_with_the_last_status() {
    assert_eq!(run(&["-c", "false"], "").2, 1);
    assert_eq!(run(&["-c", "false\ntrue"], "").2, 0);
    assert_eq!(run(&["-c", "true\nfalse"], "").2, 1);
    let (_, err, status) = run(&["-c", "no-such-command-here"], "");
    assert_eq!(
        (err.as_str(), status),
        ("no-such-command-here: command not found\n", 127)
    );
}

#[test]
fn exit_stops_and_sets_the_status() {
    assert_eq!(
        run(&["-c", "exit 7\necho never"], ""),
        ("".into(), "".into(), 7)
    );
    assert_eq!(run(&[], "exit(4)\n\"never\""), ("".into(), "".into(), 4));
}

#[test]
fn dash_c_can_switch_to_rscript() {
    let (out, _, status) = run(&["-c", "!!\nmap(range(1, 4), fn(x) -> x * x)"], "");
    assert_eq!((out.as_str(), status), ("[1, 4, 9]\n", 0));
}

#[test]
fn dash_c_args_skip_the_name_like_sh() {
    let (out, _, _) = run(&["-c", "echo $args", "name", "a", "b c"], "");
    assert_eq!(out, "a b c\n");
}

#[test]
fn files_run_as_rscript_with_args() {
    let path = script(
        "greet.rsh",
        "#!/usr/bin/env rshell\n\
         # A comment.\n\
         let greet = fn(name) ->\n\
         \x20 \"hello, \" ++ name\n\
         \n\
         map(args, greet)\n\
         !! echo from a command\n",
    );
    let (out, err, status) = run(&[path.to_str().unwrap(), "ann", "bo"], "");
    assert_eq!(err, "");
    assert_eq!(out, "[\"hello, ann\", \"hello, bo\"]\nfrom a command\n");
    assert_eq!(status, 0);
}

#[test]
fn stdin_scripts_have_no_args() {
    assert_eq!(run(&[], "args").0, "[]\n");
}

#[test]
fn help_shows_rscript_and_rshell_functions_whole() {
    let (out, err, status) = run(&[], "help()");
    assert_eq!((err.as_str(), status), ("", 0));
    assert!(out.contains("files() or files(dir)"), "{out}");
    assert!(out.contains("map(list, f)"), "{out}");
    assert!(
        !out.contains('…'),
        "help() table cuts something off:\n{out}"
    );
    // Calling one wrongly shows the same usage.
    assert_eq!(run(&[], "cd(1)").1, "error: usage: cd() or cd(dir)\n");
}

#[test]
fn rscript_errors_fail_with_status_1() {
    let (out, err, status) = run(&[], "1 + 1\nfib(1 +)\n");
    assert_eq!(out, "2\n");
    assert!(err.starts_with("parse error: line 1, column 8"), "{err}");
    assert_eq!(status, 1);
}

#[test]
fn unfinished_input_at_the_end_is_an_error() {
    let (_, err, status) = run(&[], "let f = fn(x) -> [x,\n");
    assert!(err.contains("but the input ended"), "{err}");
    assert_eq!(status, 1);
}

#[test]
fn missing_files_and_bad_options() {
    let (_, err, status) = run(&["/no/such/script.rsh"], "");
    assert_eq!(
        (err.as_str(), status),
        (
            "rshell: /no/such/script.rsh: No such file or directory\n",
            127
        )
    );
    assert_eq!(run(&["-x"], "").2, 2);
    assert_eq!(run(&["-c"], "").2, 2);
    assert_eq!(run(&["-l", "-c", "echo login"], "").0, "login\n");
}

#[test]
fn blocks_stop_at_the_first_failure() {
    let (out, err, status) = run(&[], "!-\necho a\nfalse\necho b\n-!\n");
    assert_eq!(out, "a\n");
    assert!(err.contains("`false` failed with status 1"), "{err}");
    assert_eq!(status, 1);
}
