//! Turns a line of input into a [`Pipeline`] of [`SimpleCommand`]s.
//!
//! Supported syntax:
//! - words separated by whitespace
//! - `'single quotes'` (everything literal), `"double quotes"` (`\"` and `\\` escapes)
//! - backslash escapes outside quotes
//! - `~` and `~/...` at the start of an unquoted word expand to `$HOME`
//! - `$name` and `$(expression)`, also inside double quotes. A word that is
//!   *only* a `$name`/`$(...)` becomes one argument per item if it's a list.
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

/// A `$name` or `$(expression)` found in a command line.
#[derive(Debug, PartialEq, Eq)]
pub enum Var {
    Name(String),
    Expr(String),
}

/// Turns a [`Var`] into arguments: one, or one per item of a list.
///
/// The parser doesn't know how variables work; the shell passes this in. That
/// keeps the parser independent of rscript, and easy to test.
pub type Expander<'a> = dyn FnMut(Var) -> Result<Vec<String>, String> + 'a;

pub fn parse(input: &str, expand: &mut Expander) -> Result<Pipeline, String> {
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
            Some('>') => current.stdout = Some(parse_redirect(&mut chars, expand)?),
            Some(_) => {
                let word = read_word(&mut chars, expand)?;
                // `2>file`: an unquoted "1" or "2" directly followed by '>' is a file
                // descriptor, not an argument. (`2 >file` or `"2">file` are arguments.)
                let is_fd = !word.quoted && chars.peek() == Some(&'>');
                match word.args.as_slice() {
                    [fd] if is_fd && fd == "1" => {
                        current.stdout = Some(parse_redirect(&mut chars, expand)?)
                    }
                    [fd] if is_fd && fd == "2" => {
                        current.stderr = Some(parse_redirect(&mut chars, expand)?)
                    }
                    _ => current.argv.extend(word.args),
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
fn parse_redirect(chars: &mut Peekable<Chars>, expand: &mut Expander) -> Result<Redirect, String> {
    chars.next(); // the '>'
    let append = chars.next_if_eq(&'>').is_some();
    skip_whitespace(chars);
    match chars.peek() {
        None => Err(syntax_error("newline")),
        Some(&c) if c == '|' || c == '>' => Err(syntax_error(&c.to_string())),
        Some(_) => match read_word(chars, expand)?.args.as_slice() {
            [path] => Ok(Redirect {
                path: path.clone(),
                append,
            }),
            _ => Err("redirect needs exactly one file name".to_string()),
        },
    }
}

/// What one word of input turned into.
struct Word {
    /// Usually one argument, but a `$list` on its own gives one per item.
    args: Vec<String>,
    /// True if any part of the word was quoted, escaped or expanded.
    quoted: bool,
}

/// Reads one word, handling quotes, escapes and `$`, and stops at whitespace, `|` or `>`.
fn read_word(chars: &mut Peekable<Chars>, expand: &mut Expander) -> Result<Word, String> {
    if let Some(args) = read_whole_word_var(chars, expand)? {
        return Ok(Word { args, quoted: true });
    }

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
                        '\\' => match chars.next_if(|&n| n == '"' || n == '\\' || n == '$') {
                            Some(escaped) => text.push(escaped),
                            None => text.push('\\'),
                        },
                        '$' => push_var(&mut text, chars, expand)?,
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
            '$' => {
                quoted = true;
                push_var(&mut text, chars, expand)?;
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

    Ok(Word {
        args: vec![text],
        quoted,
    })
}

/// If the next word is exactly one `$name` or `$(...)`, consumes it and
/// returns all of its arguments. Otherwise consumes nothing.
fn read_whole_word_var(
    chars: &mut Peekable<Chars>,
    expand: &mut Expander,
) -> Result<Option<Vec<String>>, String> {
    if chars.peek() != Some(&'$') {
        return Ok(None);
    }
    // Look ahead on a copy, so nothing is consumed if this isn't a whole word.
    let mut ahead = chars.clone();
    ahead.next();
    let Some(var) = read_var(&mut ahead)? else {
        return Ok(None);
    };
    if !ahead.peek().is_none_or(|&c| is_word_boundary(c)) {
        return Ok(None); // Part of a longer word, like `$dir/main.rs`.
    }
    *chars = ahead;
    expand(var).map(Some)
}

/// Expands the variable after a `$` into `text`. Inside a word a list can't
/// become several arguments, so it's an error. A `$` not followed by a name or
/// `(` is just a `$`.
fn push_var(
    text: &mut String,
    chars: &mut Peekable<Chars>,
    expand: &mut Expander,
) -> Result<(), String> {
    let Some(var) = read_var(chars)? else {
        text.push('$');
        return Ok(());
    };
    let shown = match &var {
        Var::Name(name) => format!("${name}"),
        Var::Expr(expr) => format!("$({expr})"),
    };
    match expand(var)?.as_slice() {
        [arg] => {
            text.push_str(arg);
            Ok(())
        }
        _ => Err(format!(
            "{shown}: a list can only be used as a whole argument"
        )),
    }
}

/// Reads what follows a `$`: a name, or a parenthesized rscript expression.
fn read_var(chars: &mut Peekable<Chars>) -> Result<Option<Var>, String> {
    match chars.peek() {
        Some('(') => {
            chars.next();
            read_expr(chars).map(|expr| Some(Var::Expr(expr)))
        }
        Some(&c) if c.is_alphabetic() || c == '_' => {
            let mut name = String::new();
            while let Some(c) = chars.next_if(|&c| c.is_alphanumeric() || c == '_') {
                name.push(c);
            }
            Ok(Some(Var::Name(name)))
        }
        _ => Ok(None),
    }
}

/// Reads up to the `)` matching an already-read `(`, skipping over nested
/// parentheses and over `)` inside rscript strings (which may contain `\"`).
fn read_expr(chars: &mut Peekable<Chars>) -> Result<String, String> {
    let mut expr = String::new();
    let mut depth = 0;
    let mut in_string = false;
    let mut escaped = false;
    for c in chars.by_ref() {
        if in_string {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
        } else {
            match c {
                '"' => in_string = true,
                '(' => depth += 1,
                ')' if depth == 0 => return Ok(expr),
                ')' => depth -= 1,
                _ => {}
            }
        }
        expr.push(c);
    }
    Err("missing `)` after `$(`".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses with a few fixed variables, standing in for rscript.
    fn parse(input: &str) -> Result<Pipeline, String> {
        super::parse(input, &mut |var| match var {
            Var::Name(name) if name == "dir" => Ok(vec!["src".into()]),
            Var::Name(name) if name == "files" => Ok(vec!["a b".into(), "c".into()]),
            Var::Name(name) if name == "none" => Ok(vec![]),
            Var::Expr(expr) => Ok(vec![format!("<{expr}>")]),
            Var::Name(name) => Err(format!("${name}: undefined variable")),
        })
    }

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

    #[test]
    fn expands_variables() {
        assert_eq!(argv("ls $dir"), [["ls", "src"]]);
        assert_eq!(argv("cat $dir/main.rs"), [["cat", "src/main.rs"]]);
        assert_eq!(argv(r#"echo "in $dir now""#), [["echo", "in src now"]]);
        assert_eq!(argv("echo $(1 + 2)"), [["echo", "<1 + 2>"]]);
    }

    #[test]
    fn whole_word_lists_become_separate_args() {
        assert_eq!(argv("wc $files -l"), [["wc", "a b", "c", "-l"]]);
        assert_eq!(argv("ls $none"), [["ls"]]);
    }

    #[test]
    fn lists_inside_words_are_errors() {
        assert!(parse("echo x$files").is_err());
        assert!(parse(r#"echo "$files""#).is_err());
    }

    #[test]
    fn dollar_without_a_name_is_literal() {
        assert_eq!(argv("echo $ 5$ $5"), [["echo", "$", "5$", "$5"]]);
        assert_eq!(
            argv(r#"echo '$dir' \$dir "\$dir""#),
            [["echo", "$dir", "$dir", "$dir"]]
        );
    }

    #[test]
    fn expressions_can_contain_parens_and_strings() {
        assert_eq!(
            argv(r#"echo $(f(")") + (1))"#),
            [["echo", r#"<f(")") + (1)>"#]]
        );
        // An escaped quote doesn't end the string, so its `)` isn't the end.
        assert_eq!(argv(r#"echo $(f("\")"))"#), [["echo", r#"<f("\")")>"#]]);
        assert!(parse("echo $(1 + 2").is_err());
    }

    #[test]
    fn undefined_variables_are_errors() {
        assert_eq!(
            parse("ls $nope"),
            Err("$nope: undefined variable".to_string())
        );
    }

    #[test]
    fn redirect_targets_can_be_variables() {
        let p = parse("echo hi > $dir").unwrap();
        assert_eq!(p[0].stdout, redirect("src", false));
        assert!(parse("echo hi > $files").is_err());
    }
}
