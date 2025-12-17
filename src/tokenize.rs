use std::{iter::Peekable, str::Chars};

pub struct CommandSet {
    pub commands: Vec<Vec<String>>,
    pub stdout: Option<String>,
    pub stdout_append: bool,
    pub stderr: Option<String>,
    pub stderr_append: bool,
}

pub fn tokenize(input: &str) -> CommandSet {
    let trimmed = input.trim();

    let mut chars = trimmed.chars().peekable();

    enum State {
        Unquoted,
        Single,
        Double,
        Stdout,
        Stderr,
    }

    let mut state = State::Unquoted;
    let mut args = Vec::new();
    let mut current_arg = String::new();
    let mut cmds: Vec<Vec<String>> = Vec::new();
    let mut stdout_file: Option<String> = None;
    let mut stdout_append = false;
    let mut stderr_file: Option<String> = None;
    let mut stderr_append = false;

    while let Some(ch) = chars.next() {
        match state {
            State::Unquoted => {
                match ch {
                    // TODO - JANKY make this better.
                    '2' => {
                        if current_arg.is_empty() {
                            if let Some(&next_ch) = chars.peek() {
                                if next_ch != '>' {
                                    current_arg.push(ch);
                                } else {
                                    state = State::Stderr;
                                }
                            } else {
                                current_arg.push(ch);
                            }
                        } else {
                            current_arg.push(ch);
                        }
                    }
                    '1' => {
                        if current_arg.is_empty() {
                            if let Some(&next_ch) = chars.peek() {
                                if next_ch != '>' {
                                    current_arg.push(ch);
                                } else {
                                    state = State::Stdout;
                                }
                            } else {
                                current_arg.push(ch);
                            }
                        } else {
                            current_arg.push(ch);
                        }
                    }
                    '>' => {
                        state = State::Stdout;
                        if !current_arg.is_empty() {
                            args.push(current_arg.clone());
                            current_arg.clear();
                        }
                        if !args.is_empty() {
                            cmds.push(args.clone());
                            args.clear();
                        }
                    }
                    '\'' => {
                        state = State::Single;
                    }
                    '"' => {
                        state = State::Double;
                    }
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
                    }
                    '|' => {
                        if !current_arg.is_empty() {
                            args.push(current_arg.clone());
                            current_arg.clear();
                        }
                        if !args.is_empty() {
                            cmds.push(args.clone());
                            args.clear();
                        }
                    }
                    _ => {
                        current_arg.push(ch);
                    }
                }
            }
            State::Single => match ch {
                '\'' => {
                    state = State::Unquoted;
                }
                _ => {
                    current_arg.push(ch);
                }
            },
            State::Double => match ch {
                '"' => {
                    state = State::Unquoted;
                }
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
                }
                _ => {
                    current_arg.push(ch);
                }
            },
            State::Stdout => {
                if !current_arg.is_empty() {
                    args.push(current_arg.clone());
                    current_arg.clear();
                }
                if !args.is_empty() {
                    cmds.push(args.clone());
                    args.clear();
                }
                stdout_append = ch == '>';
                let (file, _) = tokenize_file(&mut chars);
                stdout_file = Some(file);
                state = State::Unquoted;
            }
            State::Stderr => {
                if !current_arg.is_empty() {
                    args.push(current_arg.clone());
                    current_arg.clear();
                }
                if !args.is_empty() {
                    cmds.push(args.clone());
                    args.clear();
                }
                stderr_append = ch == '>';
                let (file, _) = tokenize_file(&mut chars);
                stderr_file = Some(file);
                state = State::Unquoted;
            }
        }
    }
    if !current_arg.is_empty() {
        args.push(current_arg.clone());
        current_arg.clear();
    }
    if !args.is_empty() {
        cmds.push(args.clone());
        args.clear();
    }
    return CommandSet {
        commands: cmds,
        stdout: stdout_file,
        stdout_append: stdout_append,
        stderr: stderr_file,
        stderr_append: stderr_append,
    };
}

fn tokenize_file(chars: &mut Peekable<Chars>) -> (String, bool) {
    let mut append = false;
    if let Some(&next_ch) = chars.peek() {
        if next_ch == '>' {
            append = true;
            chars.next();
        }
    }

    let mut current_arg = String::new();
    loop {
        if let Some(&next_ch) = chars.peek() {
            if next_ch == ' ' {
                chars.next();
            } else {
                break;
            }
        }
    }

    enum State {
        Unquoted,
        Single,
        Double,
    }

    let mut state = State::Unquoted;

    while let Some(ch) = chars.next() {
        match state {
            State::Unquoted => match ch {
                '\'' => {
                    state = State::Single;
                }
                '"' => {
                    state = State::Double;
                }
                '\\' => {
                    if let Some(next_char) = chars.next() {
                        current_arg.push(next_char);
                    }
                }
                ' ' => {
                    if !current_arg.is_empty() {
                        return (current_arg, append);
                    }
                }
                _ => {
                    current_arg.push(ch);
                }
            },
            State::Single => match ch {
                '\'' => {
                    state = State::Unquoted;
                }
                _ => {
                    current_arg.push(ch);
                }
            },
            State::Double => match ch {
                '"' => {
                    state = State::Unquoted;
                }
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
                }
                _ => {
                    current_arg.push(ch);
                }
            },
        }
    }

    (current_arg, append)
}
