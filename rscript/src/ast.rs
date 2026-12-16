use std::{fmt::Display, rc::Rc};

#[derive(Debug, Clone)]
pub enum Expr {
    // Literals
    Number(f64),
    Boolean(bool),
    Str(String),
    List(Vec<Expr>),
    Record(Vec<(String, Expr)>),

    // Variables and bindings
    Ident(String),
    Let(String, Box<Expr>),

    // Functions. Shared, so turning one into a value doesn't copy its body.
    Fn(Rc<FnDef>),
    Call(Box<Expr>, Vec<Expr>),

    // Operators
    Binary(Box<Expr>, BinOp, Box<Expr>),
    Unary(UnaryOp, Box<Expr>),

    // Control flow
    If(Box<Expr>, Box<Expr>, Box<Expr>),

    // Access
    FieldAccess(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),

    // Sequencing: `{ a; b; c }` evaluates to `c`. Its `let`s are local to it.
    Block(Vec<Expr>),
}

#[derive(Debug)]
pub struct FnDef {
    pub params: Vec<String>,
    pub body: Expr,
}

#[derive(Debug, Clone)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Neq,
    Lt,
    Gt,
    Lte,
    Gte,
    And,
    Or,
    Concat,
}

#[derive(Debug, Clone)]
pub enum UnaryOp {
    Neg,
    Not,
}

impl Display for BinOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BinOp::Add => write!(f, "+"),
            BinOp::Sub => write!(f, "-"),
            BinOp::Mul => write!(f, "*"),
            BinOp::Div => write!(f, "/"),
            BinOp::Mod => write!(f, "%"),
            BinOp::Eq => write!(f, "=="),
            BinOp::Neq => write!(f, "!="),
            BinOp::Lt => write!(f, "<"),
            BinOp::Gt => write!(f, ">"),
            BinOp::Lte => write!(f, "<="),
            BinOp::Gte => write!(f, ">="),
            BinOp::And => write!(f, "and"),
            BinOp::Or => write!(f, "or"),
            BinOp::Concat => write!(f, "++"),
        }
    }
}

impl Display for UnaryOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UnaryOp::Neg => write!(f, "-"),
            UnaryOp::Not => write!(f, "!"),
        }
    }
}

impl BinOp {
    /// How tightly it binds: higher binds tighter (`*` over `+`). Matches the
    /// parser's levels, from `parse_or` down to `parse_multiplication`.
    fn precedence(&self) -> u8 {
        match self {
            BinOp::Or => 1,
            BinOp::And => 2,
            BinOp::Eq | BinOp::Neq => 3,
            BinOp::Lt | BinOp::Gt | BinOp::Lte | BinOp::Gte => 4,
            BinOp::Add | BinOp::Sub | BinOp::Concat => 5,
            BinOp::Mul | BinOp::Div | BinOp::Mod => 6,
        }
    }
}

/// Unary operators bind tighter than any binary one...
const UNARY: u8 = 7;
/// ...and calls, fields and indexes tighter still.
const POSTFIX: u8 = 8;
const ATOM: u8 = 9;

impl Expr {
    /// How tightly this holds together when shown inside another expression.
    /// `let`, `if` and `fn` are 0: they extend as far right as they can, so
    /// they need parentheses anywhere an operator could follow them.
    fn precedence(&self) -> u8 {
        match self {
            Expr::Let(..) | Expr::If(..) | Expr::Fn(..) => 0,
            Expr::Binary(_, op, _) => op.precedence(),
            Expr::Unary(..) => UNARY,
            Expr::Call(..) | Expr::FieldAccess(..) | Expr::Index(..) => POSTFIX,
            _ => ATOM,
        }
    }
}

/// `expr`, in parentheses if it binds less tightly than `min`.
struct Operand<'a>(&'a Expr, u8);

impl Display for Operand<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Operand(expr, min) = *self;
        match expr.precedence() < min {
            true => write!(f, "({expr})"),
            false => write!(f, "{expr}"),
        }
    }
}

/// `items` separated by `", "`.
fn comma_separated(f: &mut std::fmt::Formatter<'_>, items: &[Expr]) -> std::fmt::Result {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            write!(f, ", ")?;
        }
        write!(f, "{item}")?;
    }
    Ok(())
}

/// Shows an expression as source that parses back to the same expression,
/// with only the parentheses that are needed.
impl Display for Expr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Expr::Number(n) => write!(f, "{n}"),
            Expr::Boolean(b) => write!(f, "{b}"),
            Expr::Str(s) => write!(f, "{}", crate::value::quoted(s)),
            Expr::List(items) => {
                write!(f, "[")?;
                comma_separated(f, items)?;
                write!(f, "]")
            }
            Expr::Record(fields) => {
                write!(f, "{{")?;
                for (i, (name, expr)) in fields.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{name}: {expr}")?;
                }
                write!(f, "}}")
            }
            Expr::Ident(name) => write!(f, "{name}"),
            Expr::Let(name, value) => write!(f, "let {name} = {value}"),
            Expr::Fn(def) => write!(f, "fn({}) -> {}", def.params.join(", "), def.body),
            Expr::Call(func, args) => {
                write!(f, "{}(", Operand(func, POSTFIX))?;
                comma_separated(f, args)?;
                write!(f, ")")
            }
            // Left-associative: `a - b - c` is `(a - b) - c`, so a right
            // operand at the same level needs parentheses, and a left one doesn't.
            Expr::Binary(left, op, right) => {
                let level = op.precedence();
                write!(
                    f,
                    "{} {op} {}",
                    Operand(left, level),
                    Operand(right, level + 1)
                )
            }
            Expr::Unary(op, expr) => write!(f, "{op}{}", Operand(expr, UNARY)),
            // The condition is parsed at the `or` level, so a `let`, `if` or
            // `fn` there needs parentheses.
            Expr::If(cond, then_expr, else_expr) => write!(
                f,
                "if {} then {then_expr} else {else_expr}",
                Operand(cond, BinOp::Or.precedence())
            ),
            // `0.x` would read as a number with a bad fraction: `(0).x`.
            Expr::FieldAccess(expr, field) if matches!(**expr, Expr::Number(_)) => {
                write!(f, "({expr}).{field}")
            }
            Expr::FieldAccess(expr, field) => write!(f, "{}.{field}", Operand(expr, POSTFIX)),
            Expr::Index(expr, index) => write!(f, "{}[{index}]", Operand(expr, POSTFIX)),
            Expr::Block(exprs) => {
                write!(f, "{{ ")?;
                for (i, expr) in exprs.iter().enumerate() {
                    if i > 0 {
                        write!(f, "; ")?;
                    }
                    write!(f, "{expr}")?;
                }
                write!(f, " }}")
            }
        }
    }
}
