//! Turns a line of input into a [`Pipeline`] of [`SimpleCommand`]s.
//!
//! Supported syntax:
//! - words separated by whitespace
//! - `'single quotes'` (everything literal), `"double quotes"` (`\"` and `\\` escapes)
//! - backslash escapes outside quotes
//! - `~` and `~/...` at the start of an unquoted word expand to `$HOME`
//! - pipes: `a | b | c`
//! - redirects: `>`, `>>`, `1>`, `1>>`, `2>`, `2>>`

use std::{env, iter::Peekable, mem, str::Chars};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub path: String,
    pub append: bool,
}

/// One command in a pipeline, e.g. `grep foo 2> errors.txt`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SimpleCommand {
    pub argv: Vec<String>,
    pub stdout: Option<Redirect>,
    pub stderr: Option<Redirect>,
}

pub type Pipeline = Vec<SimpleCommand>;

pub fn parse(input: &str) -> Result<Pipeline, String> {
    let mut pipeline = Vec::new();
    let mut current = SimpleCommand::default();
    let mut chars = input.chars().peekable();

    loop {
        skip_whitespace(&mut chars);
        match chars.peek() {
            None => break,
            Some('|') => {
                chars.next();
                if current.argv.is_empty() {
                    return Err(syntax_error("|"));
                }
                // `mem::take` moves the value out and leaves a `Default` in its place.
                pipeline.push(mem::take(&mut current));
            }
            Some('>') => current.stdout = Some(parse_redirect(&mut chars)?),
            Some(_) => {
                let word = read_word(&mut chars);
                // `2>file`: an unquoted "1" or "2" directly followed by '>' is a file
                // descriptor, not an argument. (`2 >file` or `"2">file` are arguments.)
                let is_fd = !word.quoted && chars.peek() == Some(&'>');
                match word.text.as_str() {
                    "1" if is_fd => current.stdout = Some(parse_redirect(&mut chars)?),
                    "2" if is_fd => current.stderr = Some(parse_redirect(&mut chars)?),
                    _ => current.argv.push(word.text),
                }
            }
        }
    }

    if !current.argv.is_empty() {
        pipeline.push(current);
    } else if !pipeline.is_empty() {
        // Input ended right after a `|`, like `ls |`.
        return Err(syntax_error("newline"));
    }
    Ok(pipeline)
}

fn syntax_error(token: &str) -> String {
    format!("syntax error near unexpected token `{token}'")
}

fn skip_whitespace(chars: &mut Peekable<Chars>) {
    while chars.next_if(|c| c.is_whitespace()).is_some() {}
}

fn is_word_boundary(c: char) -> bool {
    c.is_whitespace() || c == '|' || c == '>'
}

/// Parses `>file`, `>> file`, etc. Expects the next char to be `>`.
fn parse_redirect(chars: &mut Peekable<Chars>) -> Result<Redirect, String> {
    chars.next(); // the '>'
    let append = chars.next_if_eq(&'>').is_some();
    skip_whitespace(chars);
    match chars.peek() {
        None => Err(syntax_error("newline")),
        Some(&c) if c == '|' || c == '>' => Err(syntax_error(&c.to_string())),
        Some(_) => Ok(Redirect {
            path: read_word(chars).text,
            append,
        }),
    }
}

struct Word {
    text: String,
    /// True if any part of the word was quoted or escaped.
    quoted: bool,
}

/// Reads one word, handling quotes and escapes, and stops at whitespace, `|` or `>`.
fn read_word(chars: &mut Peekable<Chars>) -> Word {
    let mut text = String::new();
    let mut quoted = false;
    let starts_with_tilde = chars.peek() == Some(&'~');

    while let Some(&c) = chars.peek() {
        if is_word_boundary(c) {
            break;
        }
        chars.next();
        match c {
            '\'' => {
                quoted = true;
                // Everything up to the closing quote is literal.
                for c in chars.by_ref() {
                    if c == '\'' {
                        break;
                    }
                    text.push(c);
                }
            }
            '"' => {
                quoted = true;
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next_if(|&n| n == '"' || n == '\\') {
                            Some(escaped) => text.push(escaped),
                            None => text.push('\\'),
                        },
                        _ => text.push(c),
                    }
                }
            }
            '\\' => {
                quoted = true;
                if let Some(escaped) = chars.next() {
                    text.push(escaped);
                }
            }
            _ => text.push(c),
        }
    }

    if starts_with_tilde
        && (text == "~" || text.starts_with("~/"))
        && let Ok(home) = env::var("HOME")
    {
        text.replace_range(..1, &home);
    }

    Word { text, quoted }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(input: &str) -> Vec<Vec<String>> {
        parse(input).unwrap().into_iter().map(|c| c.argv).collect()
    }

    fn redirect(path: &str, append: bool) -> Option<Redirect> {
        Some(Redirect {
            path: path.to_string(),
            append,
        })
    }

    #[test]
    fn splits_words() {
        assert_eq!(argv("  ls   -la\tsrc "), [["ls", "-la", "src"]]);
    }

    #[test]
    fn handles_quotes_and_escapes() {
        assert_eq!(
            argv(r#"echo 'a  b' "c \"d\"" e\ f"#),
            [["echo", "a  b", r#"c "d""#, "e f"]]
        );
        // Quotes inside a word join with the rest of the word.
        assert_eq!(argv(r#"echo foo'bar'"baz""#), [["echo", "foobarbaz"]]);
    }

    #[test]
    fn keeps_empty_quoted_args() {
        assert_eq!(argv(r#"printf "" x"#), [["printf", "", "x"]]);
    }

    #[test]
    fn splits_pipes() {
        assert_eq!(argv("a|b | c"), [vec!["a"], vec!["b"], vec!["c"]]);
    }

    #[test]
    fn parses_redirects_without_eating_filename() {
        let p = parse("echo hi >out.txt").unwrap();
        assert_eq!(p[0].argv, ["echo", "hi"]);
        assert_eq!(p[0].stdout, redirect("out.txt", false));
    }

    #[test]
    fn distinguishes_truncate_and_append() {
        let p = parse("cmd 2> err >> out").unwrap();
        assert_eq!(p[0].stderr, redirect("err", false));
        assert_eq!(p[0].stdout, redirect("out", true));

        let p = parse("cmd 1>out 2>>err").unwrap();
        assert_eq!(p[0].stdout, redirect("out", false));
        assert_eq!(p[0].stderr, redirect("err", true));
    }

    #[test]
    fn args_after_redirect_belong_to_same_command() {
        let p = parse("echo hi > f bye").unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].argv, ["echo", "hi", "bye"]);
    }

    #[test]
    fn digits_are_normal_args_unless_followed_by_redirect() {
        assert_eq!(argv("echo 1 2 12"), [["echo", "1", "2", "12"]]);
        let p = parse(r#"echo "2">f"#).unwrap();
        assert_eq!(p[0].argv, ["echo", "2"]);
        assert_eq!(p[0].stdout, redirect("f", false));
    }

    #[test]
    fn redirect_applies_to_its_own_command_in_pipeline() {
        let p = parse("a 2>e | b > o").unwrap();
        assert_eq!(p[0].stderr, redirect("e", false));
        assert_eq!(p[1].stdout, redirect("o", false));
    }

    #[test]
    fn reports_syntax_errors() {
        assert!(parse("echo >").is_err());
        assert!(parse("echo >>").is_err());
        assert!(parse("| ls").is_err());
        assert!(parse("ls |").is_err());
        assert!(parse("ls || wc").is_err());
    }

    #[test]
    fn empty_input_is_empty_pipeline() {
        assert!(parse("").unwrap().is_empty());
        assert!(parse("   ").unwrap().is_empty());
    }
}
