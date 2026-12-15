use nom::{
    IResult, Parser,
    branch::alt,
    bytes::complete::{tag, take_till, take_while1},
    character::complete::{char, digit1, multispace0, multispace1},
    multi::separated_list0,
    sequence::delimited,
};

use std::{fmt, rc::Rc};

use crate::ast::{BinOp, Expr, FnDef, UnaryOp};

// ---------------------------------------------------------------------------
// Top-level: program is a semicolon-separated sequence of statements
// ---------------------------------------------------------------------------

/// Parses a whole program into its top-level statements.
pub fn parse(source: &str) -> Result<Vec<Expr>, ParseError> {
    let rest = match parse_statements(source) {
        Ok(("", statements)) => return Ok(statements),
        Ok((rest, _)) => rest,
        Err(nom::Err::Error(e) | nom::Err::Failure(e)) => e.input,
        Err(nom::Err::Incomplete(_)) => "",
    };
    Err(ParseError::at(source, rest))
}

/// Where parsing stopped, and the text it couldn't make sense of.
#[derive(Debug, PartialEq)]
pub struct ParseError {
    pub line: usize,
    pub column: usize,
    pub near: String,
}

impl ParseError {
    /// `rest` is the unparsed end of `source`, so where it starts is where
    /// the error is.
    fn at(source: &str, rest: &str) -> Self {
        let before = &source[..source.len() - rest.len()];
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        Self {
            line: before.matches('\n').count() + 1,
            column: before[line_start..].chars().count() + 1,
            near: rest.lines().next().unwrap_or("").chars().take(20).collect(),
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, column {}: ", self.line, self.column)?;
        if self.near.is_empty() {
            write!(f, "unexpected end of input")
        } else {
            write!(f, "unexpected `{}`", self.near)
        }
    }
}

/// Zero or more statements separated by `;`, with an optional trailing `;`.
/// Used for whole programs and for `{ ... }` blocks.
fn parse_statements(input: &str) -> IResult<&str, Vec<Expr>> {
    let (mut input, _) = multispace0(input)?;
    let mut statements = Vec::new();
    while let Ok((rest, statement)) = parse_statement(input) {
        statements.push(statement);
        let (rest, _) = multispace0(rest)?;
        input = rest;
        match char::<_, nom::error::Error<&str>>(';').parse(rest) {
            Ok((rest, _)) => (input, _) = multispace0(rest)?,
            Err(_) => break,
        }
    }
    Ok((input, statements))
}

fn parse_statement(input: &str) -> IResult<&str, Expr> {
    let (input, _) = multispace0(input)?;
    if let Ok(result) = parse_let(input) {
        return Ok(result);
    }
    parse_expr(input)
}

// ---------------------------------------------------------------------------
// Let binding: let name = expr
// ---------------------------------------------------------------------------

fn parse_let(input: &str) -> IResult<&str, Expr> {
    let (input, _) = tag::<&str, &str, nom::error::Error<&str>>("let")(input)?;
    let (input, _) = multispace1(input)?;
    let (input, name) = parse_ident_str(input)?;
    let (input, _) = multispace0(input)?;
    let (input, _) = char('=').parse(input)?;
    if input.starts_with('=') {
        return Err(nom::Err::Error(nom::error::Error::new(
            input,
            nom::error::ErrorKind::Tag,
        )));
    }
    let (input, _) = multispace0(input)?;
    let (input, value) = parse_expr(input)?;
    Ok((input, Expr::Let(name.to_string(), Box::new(value))))
}

// ---------------------------------------------------------------------------
// Expression: if / fn / or-chain
// ---------------------------------------------------------------------------

fn parse_expr(input: &str) -> IResult<&str, Expr> {
    let (input, _) = multispace0(input)?;
    if let Ok(result) = parse_if(input) {
        return Ok(result);
    }
    if let Ok(result) = parse_fn_def(input) {
        return Ok(result);
    }
    parse_or(input)
}

fn parse_if(input: &str) -> IResult<&str, Expr> {
    let (input, _) = tag::<&str, &str, nom::error::Error<&str>>("if")(input)?;
    let (input, _) = multispace1(input)?;
    let (input, cond) = parse_or(input)?;
    let (input, _) = multispace0(input)?;
    let (input, _) = tag::<&str, &str, nom::error::Error<&str>>("then")(input)?;
    let (input, _) = multispace1(input)?;
    let (input, then_expr) = parse_expr(input)?;
    let (input, _) = multispace0(input)?;
    let (input, _) = tag::<&str, &str, nom::error::Error<&str>>("else")(input)?;
    let (input, _) = multispace1(input)?;
    let (input, else_expr) = parse_expr(input)?;
    Ok((
        input,
        Expr::If(Box::new(cond), Box::new(then_expr), Box::new(else_expr)),
    ))
}

fn parse_fn_def(input: &str) -> IResult<&str, Expr> {
    let (input, _) = tag::<&str, &str, nom::error::Error<&str>>("fn")(input)?;
    let (input, _) = multispace0(input)?;
    let (input, _) = char('(').parse(input)?;
    let (input, params) = separated_list0(
        delimited(
            multispace0::<_, nom::error::Error<_>>,
            char(','),
            multispace0::<_, nom::error::Error<_>>,
        ),
        parse_ident_str,
    )
    .parse(input)?;
    let (input, _) = multispace0(input)?;
    let (input, _) = char(')').parse(input)?;
    let (input, _) = multispace0(input)?;
    let (input, _) = tag::<&str, &str, nom::error::Error<&str>>("->")(input)?;
    let (input, _) = multispace0(input)?;
    let (input, body) = parse_expr(input)?;
    let params = params.into_iter().map(String::from).collect();
    Ok((input, Expr::Fn(Rc::new(FnDef { params, body }))))
}

// ---------------------------------------------------------------------------
// Binary operators by precedence (low → high)
// ---------------------------------------------------------------------------

fn parse_or(input: &str) -> IResult<&str, Expr> {
    let (input, mut left) = parse_and(input)?;
    let mut remaining = input;
    loop {
        let snap = remaining;
        let Ok((input, _)) = multispace1::<_, nom::error::Error<_>>(remaining) else {
            break;
        };
        let Ok((input, _)) = tag::<&str, &str, nom::error::Error<&str>>("or")(input) else {
            break;
        };
        if input
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            remaining = snap;
            break;
        }
        let (input, _) = multispace1::<_, nom::error::Error<_>>(input)?;
        let (input, right) = parse_and(input)?;
        left = Expr::Binary(Box::new(left), BinOp::Or, Box::new(right));
        remaining = input;
    }
    Ok((remaining, left))
}

fn parse_and(input: &str) -> IResult<&str, Expr> {
    let (input, mut left) = parse_equality(input)?;
    let mut remaining = input;
    loop {
        let snap = remaining;
        let Ok((input, _)) = multispace1::<_, nom::error::Error<_>>(remaining) else {
            break;
        };
        let Ok((input, _)) = tag::<&str, &str, nom::error::Error<&str>>("and")(input) else {
            break;
        };
        if input
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            remaining = snap;
            break;
        }
        let (input, _) = multispace1::<_, nom::error::Error<_>>(input)?;
        let (input, right) = parse_equality(input)?;
        left = Expr::Binary(Box::new(left), BinOp::And, Box::new(right));
        remaining = input;
    }
    Ok((remaining, left))
}

fn parse_equality(input: &str) -> IResult<&str, Expr> {
    let (input, mut left) = parse_comparison(input)?;
    let mut remaining = input;
    loop {
        let r = delimited(
            multispace0::<_, nom::error::Error<_>>,
            alt((tag("=="), tag("!="))),
            multispace0::<_, nom::error::Error<_>>,
        )
        .parse(remaining);
        match r {
            Ok((input, op)) => {
                let (input, right) = parse_comparison(input)?;
                let binop = match op {
                    "==" => BinOp::Eq,
                    "!=" => BinOp::Neq,
                    _ => unreachable!(),
                };
                left = Expr::Binary(Box::new(left), binop, Box::new(right));
                remaining = input;
            }
            Err(_) => break,
        }
    }
    Ok((remaining, left))
}

fn parse_comparison(input: &str) -> IResult<&str, Expr> {
    let (input, mut left) = parse_addition(input)?;
    let mut remaining = input;
    let r = delimited(
        multispace0::<_, nom::error::Error<_>>,
        alt((tag("<="), tag(">="), tag("<"), tag(">"))),
        multispace0::<_, nom::error::Error<_>>,
    )
    .parse(remaining);
    if let Ok((input, op)) = r {
        let (input, right) = parse_addition(input)?;
        let binop = match op {
            "<" => BinOp::Lt,
            ">" => BinOp::Gt,
            "<=" => BinOp::Lte,
            ">=" => BinOp::Gte,
            _ => unreachable!(),
        };
        left = Expr::Binary(Box::new(left), binop, Box::new(right));
        remaining = input;
    }
    Ok((remaining, left))
}

fn parse_addition(input: &str) -> IResult<&str, Expr> {
    let (input, mut left) = parse_multiplication(input)?;
    let mut remaining = input;
    loop {
        let r = delimited(
            multispace0::<_, nom::error::Error<_>>,
            alt((tag("++"), tag("+"), tag("-"))),
            multispace0::<_, nom::error::Error<_>>,
        )
        .parse(remaining);
        match r {
            Ok((input, op)) => {
                let (input, right) = parse_multiplication(input)?;
                let binop = match op {
                    "++" => BinOp::Concat,
                    "+" => BinOp::Add,
                    "-" => BinOp::Sub,
                    _ => unreachable!(),
                };
                left = Expr::Binary(Box::new(left), binop, Box::new(right));
                remaining = input;
            }
            Err(_) => break,
        }
    }
    Ok((remaining, left))
}

fn parse_multiplication(input: &str) -> IResult<&str, Expr> {
    let (input, mut left) = parse_unary(input)?;
    let mut remaining = input;
    loop {
        let r = delimited(
            multispace0::<_, nom::error::Error<_>>,
            alt((tag("*"), tag("/"), tag("%"))),
            multispace0::<_, nom::error::Error<_>>,
        )
        .parse(remaining);
        match r {
            Ok((input, op)) => {
                let (input, right) = parse_unary(input)?;
                let binop = match op {
                    "*" => BinOp::Mul,
                    "/" => BinOp::Div,
                    "%" => BinOp::Mod,
                    _ => unreachable!(),
                };
                left = Expr::Binary(Box::new(left), binop, Box::new(right));
                remaining = input;
            }
            Err(_) => break,
        }
    }
    Ok((remaining, left))
}

// ---------------------------------------------------------------------------
// Unary: - !
// ---------------------------------------------------------------------------

fn parse_unary(input: &str) -> IResult<&str, Expr> {
    let (input, _) = multispace0(input)?;
    if let Ok((input, _)) = char::<&str, nom::error::Error<&str>>('!').parse(input) {
        let (input, expr) = parse_unary(input)?;
        return Ok((input, Expr::Unary(UnaryOp::Not, Box::new(expr))));
    }
    if input.starts_with('-') && input.len() > 1 && !input[1..].starts_with(' ') {
        let (input, _) = char('-').parse(input)?;
        let (input, expr) = parse_unary(input)?;
        return Ok((input, Expr::Unary(UnaryOp::Neg, Box::new(expr))));
    }
    parse_postfix(input)
}

// ---------------------------------------------------------------------------
// Postfix: call (), field access ., index []
// ---------------------------------------------------------------------------

fn parse_postfix(input: &str) -> IResult<&str, Expr> {
    let (input, mut expr) = parse_atom(input)?;
    let mut remaining = input;
    loop {
        if let Ok((input, _)) = char::<&str, nom::error::Error<&str>>('(').parse(remaining) {
            let (input, args) = separated_list0(
                delimited(
                    multispace0::<_, nom::error::Error<_>>,
                    char(','),
                    multispace0::<_, nom::error::Error<_>>,
                ),
                parse_expr,
            )
            .parse(input)?;
            let (input, _) = multispace0(input)?;
            let (input, _) = char(')').parse(input)?;
            expr = Expr::Call(Box::new(expr), args);
            remaining = input;
            continue;
        }
        if let Ok((input, _)) = char::<&str, nom::error::Error<&str>>('.').parse(remaining) {
            let (input, field) = parse_ident_str(input)?;
            expr = Expr::FieldAccess(Box::new(expr), field.to_string());
            remaining = input;
            continue;
        }
        if let Ok((input, _)) = char::<&str, nom::error::Error<&str>>('[').parse(remaining) {
            let (input, _) = multispace0(input)?;
            let (input, index) = parse_expr(input)?;
            let (input, _) = multispace0(input)?;
            let (input, _) = char(']').parse(input)?;
            expr = Expr::Index(Box::new(expr), Box::new(index));
            remaining = input;
            continue;
        }
        break;
    }
    Ok((remaining, expr))
}

// ---------------------------------------------------------------------------
// Atoms
// ---------------------------------------------------------------------------

fn parse_atom(input: &str) -> IResult<&str, Expr> {
    let (input, _) = multispace0(input)?;
    alt((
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
    ))
    .parse(input)
}

/// `{ statement; statement; ... }`
fn parse_block(input: &str) -> IResult<&str, Expr> {
    let (input, _) = char('{').parse(input)?;
    let (input, statements) = parse_statements(input)?;
    let (input, _) = char('}').parse(input)?;
    Ok((input, Expr::Block(statements)))
}

fn parse_number(input: &str) -> IResult<&str, Expr> {
    let (input, whole) = digit1(input)?;
    if let Ok((input, _)) = char::<&str, nom::error::Error<&str>>('.').parse(input) {
        let (input, frac) = digit1(input)?;
        let num: f64 = format!("{}.{}", whole, frac).parse().unwrap();
        Ok((input, Expr::Number(num)))
    } else {
        let num: f64 = whole.parse().unwrap();
        Ok((input, Expr::Number(num)))
    }
}

fn parse_bool(input: &str) -> IResult<&str, Expr> {
    // Read the whole word, so a name like `trueish` isn't `true` + `ish`.
    let (rest, word) = take_while1(|c: char| c.is_alphanumeric() || c == '_')(input)?;
    match word {
        "true" => Ok((rest, Expr::Boolean(true))),
        "false" => Ok((rest, Expr::Boolean(false))),
        _ => Err(nom::Err::Error(nom::error::Error::new(
            input,
            nom::error::ErrorKind::Tag,
        ))),
    }
}

fn parse_string(input: &str) -> IResult<&str, Expr> {
    let (input, _) = char('"').parse(input)?;
    let (input, val) = take_till(|c| c == '"')(input)?;
    let (input, _) = char('"').parse(input)?;
    Ok((input, Expr::Str(val.to_string())))
}

fn parse_list(input: &str) -> IResult<&str, Expr> {
    let (input, _) = char('[').parse(input)?;
    let (input, items) = separated_list0(
        delimited(
            multispace0::<_, nom::error::Error<_>>,
            char(','),
            multispace0::<_, nom::error::Error<_>>,
        ),
        delimited(
            multispace0::<_, nom::error::Error<_>>,
            parse_expr,
            multispace0::<_, nom::error::Error<_>>,
        ),
    )
    .parse(input)?;
    let (input, _) = multispace0(input)?;
    let (input, _) = char(']').parse(input)?;
    Ok((input, Expr::List(items)))
}

fn parse_record(input: &str) -> IResult<&str, Expr> {
    let (input, _) = char('{').parse(input)?;
    let (input, fields) = separated_list0(
        delimited(
            multispace0::<_, nom::error::Error<_>>,
            char(','),
            multispace0::<_, nom::error::Error<_>>,
        ),
        parse_record_field,
    )
    .parse(input)?;
    let (input, _) = multispace0(input)?;
    let (input, _) = char('}').parse(input)?;
    Ok((input, Expr::Record(fields)))
}

fn parse_record_field(input: &str) -> IResult<&str, (String, Expr)> {
    let (input, _) = multispace0(input)?;
    let (input, name) = parse_ident_str(input)?;
    let (input, _) = multispace0(input)?;
    let (input, _) = char(':').parse(input)?;
    let (input, _) = multispace0(input)?;
    let (input, value) = parse_expr(input)?;
    let (input, _) = multispace0(input)?;
    Ok((input, (name.to_string(), value)))
}

fn parse_ident(input: &str) -> IResult<&str, Expr> {
    let (input, name) = parse_ident_str(input)?;
    Ok((input, Expr::Ident(name.to_string())))
}

fn parse_ident_str(input: &str) -> IResult<&str, &str> {
    let (remaining, name) = take_while1(|c: char| c.is_alphanumeric() || c == '_')(input)?;
    if !name.starts_with(|c: char| c.is_alphabetic() || c == '_') {
        return Err(nom::Err::Error(nom::error::Error::new(
            input,
            nom::error::ErrorKind::Alpha,
        )));
    }
    match name {
        "let" | "if" | "then" | "else" | "fn" | "true" | "false" | "and" | "or" => Err(
            nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Tag)),
        ),
        _ => Ok((remaining, name)),
    }
}

fn parse_paren(input: &str) -> IResult<&str, Expr> {
    let (input, _) = char('(').parse(input)?;
    let (input, _) = multispace0(input)?;
    let (input, expr) = parse_expr(input)?;
    let (input, _) = multispace0(input)?;
    let (input, _) = char(')').parse(input)?;
    Ok((input, expr))
}
