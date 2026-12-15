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

impl Display for Expr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Expr::Number(n) => write!(f, "{}", n),
            Expr::Boolean(b) => write!(f, "{}", b),
            Expr::Str(s) => write!(f, "\"{}\"", s),
            Expr::List(l) => {
                write!(f, "[")?;
                for (i, e) in l.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", e)?;
                }
                write!(f, "]")
            }
            Expr::Record(fields) => {
                write!(f, "{{")?;
                for (i, (name, expr)) in fields.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}: {}", name, expr)?;
                }
                write!(f, "}}")
            }
            Expr::Ident(name) => write!(f, "{}", name),
            Expr::Let(name, value) => write!(f, "let {} = {}", name, value),
            Expr::Fn(def) => write!(f, "fn({}) -> {}", def.params.join(", "), def.body),
            Expr::Call(func, args) => {
                write!(f, "{}(", func)?;
                for (i, arg) in args.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", arg)?;
                }
                write!(f, ")")
            }
            Expr::Binary(left, op, right) => write!(f, "{} {} {}", left, op, right),
            Expr::Unary(op, expr) => write!(f, "{}{}", op, expr),
            Expr::If(cond, then_expr, else_expr) => {
                write!(f, "if {} then {} else {}", cond, then_expr, else_expr)
            }
            Expr::FieldAccess(expr, field) => write!(f, "{}.{}", expr, field),
            Expr::Index(expr, index) => write!(f, "{}[{}]", expr, index),
            Expr::Block(exprs) => {
                write!(f, "{{ ")?;
                for (i, expr) in exprs.iter().enumerate() {
                    if i > 0 {
                        write!(f, "; ")?;
                    }
                    write!(f, "{}", expr)?;
                }
                write!(f, " }}")
            }
        }
    }
}
