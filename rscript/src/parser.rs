//! Turns rscript source into [`Expr`]s.
//!
//! Errors report the *furthest* point the parser reached, and what it
//! expected there. Whenever the parser looks for something specific (an
//! expression, a `)`, `then`, ...) and doesn't find it, it records that with
//! [`expected`]. Many attempts fail on the way to a successful parse (is this
//! a record or a block?), but those never get as far as the real mistake, so
//! the furthest failure is almost always the one worth reporting.

use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
};

use nom::{
    IResult, Parser,
    branch::alt,
    bytes::complete::{tag, take_while1},
    character::complete::{char, digit1, multispace0},
    error::{Error, ErrorKind},
    multi::separated_list0,
    sequence::delimited,
};

use crate::ast::{BinOp, Expr, FnDef, UnaryOp};

type Res<'a, O> = IResult<&'a str, O>;

/// Parses a whole program into its top-level statements.
pub fn parse(source: &str) -> Result<Vec<Expr>, ParseError> {
    // Comments become spaces, so the rest of the parser never sees them, and
    // error positions still match the original text.
    let blanked = blank_comments(source);
    FURTHEST.take(); // Forget the last parse's failures.
    let rest = match parse_statements(&blanked) {
        Ok(("", statements)) => return Ok(statements),
        Ok((rest, _)) => rest,
        Err(nom::Err::Error(e) | nom::Err::Failure(e)) => e.input,
        Err(nom::Err::Incomplete(_)) => "",
    };

    // Either the furthest recorded failure, or (if parsing stopped further
    // along than that) the point where it stopped, with nothing expected.
    let furthest = FURTHEST.take();
    let (remaining, expected) = match furthest.remaining {
        Some(remaining) if remaining <= rest.len() => (remaining, furthest.expected),
        _ => (rest.len(), Vec::new()),
    };
    Err(ParseError::new(
        source,
        &blanked,
        blanked.len() - remaining,
        expected,
    ))
}

// ---------------------------------------------------------------------------
// Error reporting
// ---------------------------------------------------------------------------

/// The furthest position a parse failed at, and what it expected there.
#[derive(Default)]
struct Furthest {
    /// How much input was left there (less left = further along).
    remaining: Option<usize>,
    /// Like "an expression" or "`)`", in the order first recorded.
    expected: Vec<String>,
}

thread_local! {
    // A parser function only gets its input, so this is how failures deep
    // down reach `parse`. (Each thread parses one thing at a time.)
    static FURTHEST: RefCell<Furthest> = RefCell::default();
}

/// Records that `what` was expected at `input`, if no failure so far got
/// further. A failure at the same spot adds to what was expected there.
fn expected(input: &str, what: &str) {
    FURTHEST.with_borrow_mut(|furthest| match furthest.remaining {
        Some(remaining) if input.len() > remaining => {} // Not as far.
        Some(remaining) if input.len() == remaining => {
            if !furthest.expected.iter().any(|e| e == what) {
                furthest.expected.push(what.to_string());
            }
        }
        _ => {
            furthest.remaining = Some(input.len());
            furthest.expected = vec![what.to_string()];
        }
    });
}

/// `parser`, recording that `what` was expected if it fails.
fn expect<'a, O>(
    what: &'static str,
    mut parser: impl FnMut(&'a str) -> Res<'a, O>,
) -> impl FnMut(&'a str) -> Res<'a, O> {
    move |input| parser(input).inspect_err(|_| expected(input, what))
}

/// The exact text `token` (like `)` or `->`), recorded as expected if missing.
fn token<'a>(token: &'static str) -> impl FnMut(&'a str) -> Res<'a, &'a str> {
    move |input| tag(token)(input).inspect_err(|_| expected(input, &format!("`{token}`")))
}

/// The keyword `word` as a whole word: `if` doesn't match the start of `iffy`.
fn keyword<'a>(word: &'static str) -> impl FnMut(&'a str) -> Res<'a, &'a str> {
    move |input| {
        let (rest, matched) = tag(word)(input)?;
        match rest.starts_with(is_name_char) {
            true => Err(error(input)),
            false => Ok((rest, matched)),
        }
    }
}

/// A plain parse failure at `input`. What it means is recorded separately.
fn error(input: &str) -> nom::Err<Error<&str>> {
    nom::Err::Error(Error::new(input, ErrorKind::Verify))
}

// ---------------------------------------------------------------------------
// Nesting
// ---------------------------------------------------------------------------

/// How deeply expressions may nest. Everything that works on a parsed program
/// (evaluating, showing, even freeing it) recurses once per level, and
/// running out of stack would crash the whole process: rshell included.
/// Chains count as nesting too: `1 + 2 + 3` is `(1 + 2) + 3`, two levels.
pub const MAX_NESTING: usize = 1000;

/// If less than this much stack is left when parsing one more level, continue
/// on a new `STACK_SEGMENT` from the heap (each level takes several frames).
const STACK_RED_ZONE: usize = 128 * 1024;
const STACK_SEGMENT: usize = 2 * 1024 * 1024;

thread_local! {
    static NESTING: Cell<usize> = const { Cell::new(0) };
}

/// One level of nesting, counted while it's alive (`Drop` undoes the count).
struct Nested;

/// Enters one more level of nesting at `input`, unless that's too deep. Too
/// deep is a `Failure`, which stops the whole parse at once: no alternative
/// could parse it either, and trying them all would take a long time.
fn nest(input: &str) -> Result<Nested, nom::Err<Error<&str>>> {
    if NESTING.get() >= MAX_NESTING {
        // The reason to report, wherever other failures got to.
        FURTHEST.set(Furthest {
            remaining: Some(input.len()),
            expected: vec![format!("less nesting ({MAX_NESTING} levels at most)")],
        });
        return Err(nom::Err::Failure(Error::new(input, ErrorKind::TooLarge)));
    }
    NESTING.set(NESTING.get() + 1);
    Ok(Nested)
}

impl Drop for Nested {
    fn drop(&mut self) {
        NESTING.set(NESTING.get() - 1);
    }
}

/// Optional whitespace.
fn ws(input: &str) -> Res<'_, &str> {
    multispace0(input)
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Where parsing failed, what it expected there, and what it found instead.
#[derive(Debug, PartialEq)]
pub struct ParseError {
    pub line: usize,
    pub column: usize,
    /// What would have been valid there, like "an expression" or "`)`".
    /// Empty if the input just couldn't continue there.
    pub expected: Vec<String>,
    /// The text found there instead, or `None` at the end of the input.
    pub found: Option<String>,
    /// The line the error is on, shown with a `^` under the column.
    pub source_line: String,
}

impl ParseError {
    /// An error `offset` bytes into `blanked` (the source, comments blanked out).
    fn new(source: &str, blanked: &str, offset: usize, expected: Vec<String>) -> Self {
        let before = &blanked[..offset];
        let line = before.matches('\n').count() + 1;
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        Self {
            line,
            column: before[line_start..].chars().count() + 1,
            expected,
            found: next_token(&blanked[offset..]),
            // Show the original line, comments and all. Blanking keeps every
            // character's line and column, so the `^` still lines up.
            source_line: source.lines().nth(line - 1).unwrap_or("").to_string(),
        }
    }
}

/// The word, number or single symbol at the start of `text`.
fn next_token(text: &str) -> Option<String> {
    let text = text.trim_start();
    let first = text.chars().next()?;
    let token = match is_name_char(first) {
        true => text.split(|c: char| !is_name_char(c)).next().unwrap_or(""),
        false => &text[..first.len_utf8()],
    };
    Some(token.to_string())
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, column {}: ", self.line, self.column)?;
        match (self.expected.as_slice(), &self.found) {
            ([], Some(found)) => write!(f, "unexpected `{found}`")?,
            ([], None) => write!(f, "unexpected end of input")?,
            (expected, Some(found)) => write!(f, "expected {}, found `{found}`", one_of(expected))?,
            (expected, None) => write!(f, "expected {}, but the input ended", one_of(expected))?,
        }
        // Then the line itself, with a `^` under the column. Copying tabs into
        // the padding keeps it lined up however wide the terminal shows tabs.
        let padding: String = self
            .source_line
            .chars()
            .take(self.column - 1)
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        write!(f, "\n  {}\n  {padding}^", self.source_line)
    }
}

/// "a", "a or b", "a, b or c".
fn one_of(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

// ---------------------------------------------------------------------------
// Unfinished input
// ---------------------------------------------------------------------------

/// Whether `source` is unfinished: it can't be parsed, but only because it
/// ended too soon (an unclosed bracket or string, or a trailing `->`, `=`,
/// `+`, `then`, ...). A REPL uses this to read another line instead of
/// reporting an error. A mistake before the end is an error right away.
pub fn is_incomplete(source: &str) -> bool {
    matches!(parse(source), Err(ParseError { found: None, .. }))
}

/// If `source` ends inside a string: the byte offset just after its opening
/// `"`. Comments and escapes like `\"` are taken into account. An editor uses
/// this to complete paths inside strings.
pub fn open_string(source: &str) -> Option<usize> {
    let mut open = None;
    let mut chars = source.char_indices();
    while let Some((i, c)) = chars.next() {
        if open.is_some() {
            match c {
                '\\' => {
                    chars.next(); // Whatever is escaped can't end the string.
                }
                '"' => open = None,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => open = Some(i + 1),
            '#' => {
                // Skip the comment, up to (not including) the newline.
                for (_, c) in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    open
}

/// Multi-line source as one line that means the same thing, for saving in a
/// line-based history. Comments are dropped; line breaks become spaces, or
/// `\n` where they are inside a string.
pub fn to_one_line(source: &str) -> String {
    let mut joined = String::new();
    for (i, line) in blank_comments(source).lines().enumerate() {
        if i > 0 {
            if open_string(&joined).is_some() {
                joined.push_str("\\n");
                joined.push_str(line); // Spaces inside a string are part of it.
                continue;
            }
            joined.truncate(joined.trim_end().len());
            joined.push(' ');
        }
        joined.push_str(line.trim_start());
    }
    joined.trim_end().to_string()
}

/// `source` with each `# comment` replaced by spaces (not inside strings).
fn blank_comments(source: &str) -> String {
    let mut result = String::with_capacity(source.len());
    let mut in_string = false;
    let mut in_comment = false;
    let mut escaped = false;
    for c in source.chars() {
        if in_comment {
            in_comment = c != '\n';
            result.push(if in_comment { ' ' } else { c });
            continue;
        }
        if in_string {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
        } else if c == '"' {
            in_string = true;
        } else if c == '#' {
            in_comment = true;
            result.push(' ');
            continue;
        }
        result.push(c);
    }
    result
}

// ---------------------------------------------------------------------------
// Statements: `statement; statement; ...`
// ---------------------------------------------------------------------------

/// Zero or more statements separated by `;`, with an optional trailing `;`.
/// Used for whole programs and for `{ ... }` blocks.
fn parse_statements(input: &str) -> Res<'_, Vec<Expr>> {
    let (mut input, _) = ws(input)?;
    let mut statements = Vec::new();
    while let Ok((rest, statement)) = parse_statement(input) {
        statements.push(statement);
        let (rest, _) = ws(rest)?;
        input = rest;
        match token(";")(rest) {
            Ok((rest, _)) => (input, _) = ws(rest)?,
            Err(_) => break,
        }
    }
    Ok((input, statements))
}

fn parse_statement(input: &str) -> Res<'_, Expr> {
    let (input, _) = ws(input)?;
    if let Ok(result) = parse_let(input) {
        return Ok(result);
    }
    parse_expr(input)
}

/// `let name = expr`
fn parse_let(input: &str) -> Res<'_, Expr> {
    let (input, _) = keyword("let")(input)?;
    let (input, _) = ws(input)?; // `keyword` already made sure `let` ends there.
    let (input, name) = expect("a name", parse_name)(input)?;
    let (input, _) = ws(input)?;
    let (input, _) = token("=")(input)?;
    if input.starts_with('=') {
        // `let x == 1`: point at the extra `=`, the likely typo.
        expected(input, "an expression");
        return Err(error(input));
    }
    let (input, value) = parse_expr(input)?;
    Ok((input, Expr::Let(name.to_string(), Box::new(value))))
}

// ---------------------------------------------------------------------------
// Expressions: if / fn / pipes and operators
// ---------------------------------------------------------------------------

fn parse_expr(input: &str) -> Res<'_, Expr> {
    let (input, _) = ws(input)?;
    if let Ok(result) = parse_if(input) {
        return Ok(result);
    }
    if let Ok(result) = parse_fn_def(input) {
        return Ok(result);
    }
    parse_pipe(input)
}

/// `if cond then a else b`
fn parse_if(input: &str) -> Res<'_, Expr> {
    let (input, _) = keyword("if")(input)?;
    let (input, cond) = parse_or(input)?;
    let (input, _) = ws(input)?;
    let (input, _) = expect("`then`", keyword("then"))(input)?;
    let (input, then_expr) = parse_expr(input)?;
    let (input, _) = ws(input)?;
    let (input, _) = expect("`else`", keyword("else"))(input)?;
    let (input, else_expr) = parse_expr(input)?;
    let if_expr = Expr::If(Box::new(cond), Box::new(then_expr), Box::new(else_expr));
    Ok((input, if_expr))
}

/// `fn(a, b) -> body`
fn parse_fn_def(input: &str) -> Res<'_, Expr> {
    let (input, _) = keyword("fn")(input)?;
    let (input, _) = ws(input)?;
    let (input, _) = token("(")(input)?;
    let (input, params) = separated_list0(
        comma,
        delimited(ws, expect("a parameter name", parse_name), ws),
    )
    .parse(input)?;
    let (input, _) = token(")")(input)?;
    let (input, _) = ws(input)?;
    let (input, _) = token("->")(input)?;
    let (input, body) = parse_expr(input)?;
    let params = params.into_iter().map(String::from).collect();
    Ok((input, Expr::Fn(Rc::new(FnDef { params, body }))))
}

/// A `,` between items, with any whitespace around it.
fn comma(input: &str) -> Res<'_, char> {
    delimited(ws, char(','), ws).parse(input)
}

/// `x |> f(a, b)` means `f(x, a, b)`, and `x |> f` means `f(x)`. It binds
/// loosest of all operators, and chains left to right:
/// `xs |> filter(keep) |> map(show)` is `map(filter(xs, keep), show)`.
fn parse_pipe(input: &str) -> Res<'_, Expr> {
    let (mut input, mut left) = parse_or(input)?;
    let mut chain = Vec::new(); // Each `|>` nests one deeper.
    while let Ok((rest, _)) = delimited(ws, tag("|>"), ws).parse(input) {
        chain.push(nest(rest)?);
        let (rest, right) = parse_or(rest)?;
        left = match right {
            Expr::Call(func, mut args) => {
                args.insert(0, left);
                Expr::Call(func, args)
            }
            func => Expr::Call(Box::new(func), vec![left]),
        };
        input = rest;
    }
    Ok((input, left))
}

/// One level of left-associative binary operators: `operand (op operand)*`.
/// `operators` pairs each operator's text with what it means; longer ones
/// that start with the same character (`<=` before `<`) must come first.
fn binary<'a>(
    input: &'a str,
    operand: fn(&str) -> Res<'_, Expr>,
    operators: &[(&'static str, BinOp)],
) -> Res<'a, Expr> {
    let (mut input, mut left) = operand(input)?;
    let mut chain = Vec::new(); // Each operand after the first nests one deeper.
    'operators: loop {
        let (after_ws, _) = ws(input)?;
        for (text, op) in operators {
            let Ok((rest, _)) = tag::<_, _, Error<&str>>(*text)(after_ws) else {
                continue;
            };
            // Word operators need a word boundary: `orange` isn't `or ange`.
            if text.starts_with(is_name_char) && rest.starts_with(is_name_char) {
                continue;
            }
            chain.push(nest(rest)?);
            let (rest, right) = operand(rest)?;
            left = Expr::Binary(Box::new(left), op.clone(), Box::new(right));
            input = rest;
            continue 'operators;
        }
        return Ok((input, left));
    }
}

fn parse_or(input: &str) -> Res<'_, Expr> {
    binary(input, parse_and, &[("or", BinOp::Or)])
}

fn parse_and(input: &str) -> Res<'_, Expr> {
    binary(input, parse_equality, &[("and", BinOp::And)])
}

fn parse_equality(input: &str) -> Res<'_, Expr> {
    binary(
        input,
        parse_comparison,
        &[("==", BinOp::Eq), ("!=", BinOp::Neq)],
    )
}

fn parse_comparison(input: &str) -> Res<'_, Expr> {
    let operators = [
        ("<=", BinOp::Lte),
        (">=", BinOp::Gte),
        ("<", BinOp::Lt),
        (">", BinOp::Gt),
    ];
    binary(input, parse_addition, &operators)
}

fn parse_addition(input: &str) -> Res<'_, Expr> {
    let operators = [("++", BinOp::Concat), ("+", BinOp::Add), ("-", BinOp::Sub)];
    binary(input, parse_multiplication, &operators)
}

fn parse_multiplication(input: &str) -> Res<'_, Expr> {
    let operators = [("*", BinOp::Mul), ("/", BinOp::Div), ("%", BinOp::Mod)];
    binary(input, parse_unary, &operators)
}

/// `-x` and `!x`.
fn parse_unary(input: &str) -> Res<'_, Expr> {
    let (input, _) = ws(input)?;
    // Every level of brackets comes back through here, so this is where the
    // stack would run out.
    let _nested = nest(input)?;
    stacker::maybe_grow(STACK_RED_ZONE, STACK_SEGMENT, || {
        if let Some(rest) = input.strip_prefix('!') {
            let (rest, expr) = parse_unary(rest)?;
            return Ok((rest, Expr::Unary(UnaryOp::Not, Box::new(expr))));
        }
        if let Some(rest) = input.strip_prefix('-')
            && !rest.starts_with(char::is_whitespace)
        {
            let (rest, expr) = parse_unary(rest)?;
            return Ok((rest, Expr::Unary(UnaryOp::Neg, Box::new(expr))));
        }
        parse_postfix(input)
    })
}

/// What can follow a value: calls `f(x)`, fields `r.name`, indexes `xs[0]`.
fn parse_postfix(input: &str) -> Res<'_, Expr> {
    let (mut input, mut expr) = parse_atom(input)?;
    let mut chain = Vec::new(); // Each call, field or index nests one deeper.
    loop {
        if input.starts_with(['(', '.', '[']) {
            chain.push(nest(input)?);
        }
        if let Some(rest) = input.strip_prefix('(') {
            let (rest, args) = separated_list0(comma, delimited(ws, parse_expr, ws)).parse(rest)?;
            let (rest, _) = token(")")(rest)?;
            expr = Expr::Call(Box::new(expr), args);
            input = rest;
        } else if let Some(rest) = input.strip_prefix('.') {
            let (rest, field) = expect("a field name", parse_name)(rest)?;
            expr = Expr::FieldAccess(Box::new(expr), field.to_string());
            input = rest;
        } else if let Some(rest) = input.strip_prefix('[') {
            let (rest, index) = delimited(ws, parse_expr, ws).parse(rest)?;
            let (rest, _) = token("]")(rest)?;
            expr = Expr::Index(Box::new(expr), Box::new(index));
            input = rest;
        } else {
            return Ok((input, expr));
        }
    }
}

// ---------------------------------------------------------------------------
// Atoms
// ---------------------------------------------------------------------------

fn parse_atom(input: &str) -> Res<'_, Expr> {
    let (input, _) = ws(input)?;
    let mut atom = alt((
        parse_number,
        parse_bool,
        parse_string,
        parse_list,
        // A record's entries start with `name:`, so anything else in braces
        // is a block. Trying the record first keeps `{}` an empty record.
        parse_record,
        parse_block,
        parse_ident,
        parse_paren,
    ));
    atom.parse(input)
        .inspect_err(|_| expected(input, "an expression"))
}

fn parse_number(input: &str) -> Res<'_, Expr> {
    let (rest, whole) = digit1(input)?;
    let Some(after_dot) = rest.strip_prefix('.') else {
        return Ok((rest, Expr::Number(whole.parse().unwrap_or_default())));
    };
    let (rest, fraction) = expect("a digit after `.`", digit1)(after_dot)?;
    let number = format!("{whole}.{fraction}").parse().unwrap_or_default();
    Ok((rest, Expr::Number(number)))
}

fn parse_bool(input: &str) -> Res<'_, Expr> {
    // Read the whole word, so a name like `trueish` isn't `true` + `ish`.
    let (rest, word) = take_while1(is_name_char)(input)?;
    match word {
        "true" => Ok((rest, Expr::Boolean(true))),
        "false" => Ok((rest, Expr::Boolean(false))),
        _ => Err(error(input)),
    }
}

/// `"text"`, with escapes `\"`, `\\`, `\n` and `\t`. A backslash before
/// anything else is kept as it is, so `"C:\dir"` means what it looks like.
fn parse_string(input: &str) -> Res<'_, Expr> {
    let Some(body) = input.strip_prefix('"') else {
        return Err(error(input));
    };
    let mut value = String::new();
    let mut chars = body.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Ok((&body[i + 1..], Expr::Str(value))),
            '\\' => match chars.next() {
                Some((_, 'n')) => value.push('\n'),
                Some((_, 't')) => value.push('\t'),
                Some((_, c @ ('"' | '\\'))) => value.push(c),
                Some((_, c)) => {
                    value.push('\\');
                    value.push(c);
                }
                None => break,
            },
            c => value.push(c),
        }
    }
    // Ran out of input before the closing quote.
    expected(&input[input.len()..], "`\"` to end the string");
    Err(error(input))
}

/// `[a, b, c]`
fn parse_list(input: &str) -> Res<'_, Expr> {
    let (input, _) = char('[').parse(input)?;
    let (input, items) = separated_list0(comma, delimited(ws, parse_expr, ws)).parse(input)?;
    let (input, _) = token("]")(input)?;
    Ok((input, Expr::List(items)))
}

/// `{name: value, ...}`
fn parse_record(input: &str) -> Res<'_, Expr> {
    let (input, _) = char('{').parse(input)?;
    let (input, fields) =
        separated_list0(comma, delimited(ws, parse_record_field, ws)).parse(input)?;
    let (input, _) = ws(input)?;
    let (input, _) = token("}")(input)?;
    Ok((input, Expr::Record(fields)))
}

fn parse_record_field(input: &str) -> Res<'_, (String, Expr)> {
    let (input, name) = expect("a field name", parse_name)(input)?;
    let (input, _) = ws(input)?;
    let (input, _) = token(":")(input)?;
    let (input, value) = parse_expr(input)?;
    Ok((input, (name.to_string(), value)))
}

/// `{ statement; statement; ... }`
fn parse_block(input: &str) -> Res<'_, Expr> {
    let (input, _) = char('{').parse(input)?;
    let (input, statements) = parse_statements(input)?;
    let (input, _) = token("}")(input)?;
    Ok((input, Expr::Block(statements)))
}

/// `( expr )`
fn parse_paren(input: &str) -> Res<'_, Expr> {
    let (input, _) = char('(').parse(input)?;
    let (input, expr) = delimited(ws, parse_expr, ws).parse(input)?;
    let (input, _) = token(")")(input)?;
    Ok((input, expr))
}

fn parse_ident(input: &str) -> Res<'_, Expr> {
    let (input, name) = parse_name(input)?;
    Ok((input, Expr::Ident(name.to_string())))
}

const KEYWORDS: &[&str] = &[
    "let", "if", "then", "else", "fn", "true", "false", "and", "or",
];

/// A variable, parameter or field name: letters, digits and `_`, not
/// starting with a digit, and not a keyword.
fn parse_name(input: &str) -> Res<'_, &str> {
    let (rest, name) = take_while1(is_name_char)(input)?;
    if name.starts_with(|c: char| c.is_ascii_digit()) || KEYWORDS.contains(&name) {
        return Err(error(input));
    }
    Ok((rest, name))
}
