use nom::{
    IResult, Parser,
    branch::alt,
    bytes::complete::{tag, take_till, take_while1},
    character::complete::{char, digit1, multispace0, multispace1},
    multi::separated_list0,
    sequence::delimited,
};

use crate::ast::{BinOp, Expr, UnaryOp};

// ---------------------------------------------------------------------------
// Top-level: program is a semicolon-separated sequence of statements
// ---------------------------------------------------------------------------

pub fn parse_program(input: &str) -> IResult<&str, Expr> {
    let (input, _) = multispace0(input)?;
    let (input, first) = parse_statement(input)?;
    let mut exprs = vec![first];
    let mut remaining = input;

    loop {
        let (input, _) = multispace0(remaining)?;
        match char::<&str, nom::error::Error<&str>>(';').parse(input) {
            Ok((input, _)) => {
                let (input, _) = multispace0(input)?;
                if input.is_empty() {
                    remaining = input;
                    break;
                }
                let (input, stmt) = parse_statement(input)?;
                exprs.push(stmt);
                remaining = input;
            }
            Err(_) => {
                remaining = input;
                break;
            }
        }
    }

    if exprs.len() == 1 {
        Ok((remaining, exprs.into_iter().next().unwrap()))
    } else {
        Ok((remaining, Expr::Block(exprs)))
    }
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
        delimited(multispace0::<_, nom::error::Error<_>>, char(','), multispace0::<_, nom::error::Error<_>>),
        parse_ident_str,
    )
    .parse(input)?;
    let (input, _) = multispace0(input)?;
    let (input, _) = char(')').parse(input)?;
    let (input, _) = multispace0(input)?;
    let (input, _) = tag::<&str, &str, nom::error::Error<&str>>("->")(input)?;
    let (input, _) = multispace0(input)?;
    let (input, body) = parse_expr(input)?;
    Ok((
        input,
        Expr::Fn(
            params.iter().map(|s| s.to_string()).collect(),
            Box::new(body),
        ),
    ))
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
        let r = delimited(multispace0::<_, nom::error::Error<_>>, alt((tag("=="), tag("!="))), multispace0::<_, nom::error::Error<_>>)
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
        let r = delimited(multispace0::<_, nom::error::Error<_>>, alt((tag("*"), tag("/"), tag("%"))), multispace0::<_, nom::error::Error<_>>)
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
                delimited(multispace0::<_, nom::error::Error<_>>, char(','), multispace0::<_, nom::error::Error<_>>),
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
        parse_record,
        parse_ident,
        parse_paren,
    ))
    .parse(input)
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
    if let Ok((input, _)) = tag::<&str, &str, nom::error::Error<&str>>("true")(input) {
        if input
            .chars()
            .next()
            .map_or(true, |c| !c.is_alphanumeric() && c != '_')
        {
            return Ok((input, Expr::Boolean(true)));
        }
    }
    if let Ok((input, _)) = tag::<&str, &str, nom::error::Error<&str>>("false")(input) {
        if input
            .chars()
            .next()
            .map_or(true, |c| !c.is_alphanumeric() && c != '_')
        {
            return Ok((input, Expr::Boolean(false)));
        }
    }
    Err(nom::Err::Error(nom::error::Error::new(
        input,
        nom::error::ErrorKind::Tag,
    )))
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
        delimited(multispace0::<_, nom::error::Error<_>>, char(','), multispace0::<_, nom::error::Error<_>>),
        delimited(multispace0::<_, nom::error::Error<_>>, parse_expr, multispace0::<_, nom::error::Error<_>>),
    )
    .parse(input)?;
    let (input, _) = multispace0(input)?;
    let (input, _) = char(']').parse(input)?;
    Ok((input, Expr::List(items)))
}

fn parse_record(input: &str) -> IResult<&str, Expr> {
    let (input, _) = char('{').parse(input)?;
    let (input, fields) = separated_list0(
        delimited(multispace0::<_, nom::error::Error<_>>, char(','), multispace0::<_, nom::error::Error<_>>),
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
    if name
        .chars()
        .next()
        .map_or(true, |c| !c.is_alphabetic() && c != '_')
    {
        return Err(nom::Err::Error(nom::error::Error::new(
            input,
            nom::error::ErrorKind::Alpha,
        )));
    }
    match name {
        "let" | "if" | "then" | "else" | "fn" | "true" | "false" | "and" | "or" => {
            Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Tag,
            )))
        }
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

pub fn parse(input: &str) -> IResult<&str, Expr> {
    parse_program(input)
}
