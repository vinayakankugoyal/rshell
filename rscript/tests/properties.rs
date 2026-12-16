//! Property tests: instead of checking chosen examples, generate thousands of
//! random programs and check things that must hold for *every* one. When a
//! property fails, proptest shrinks the input to the smallest one that still
//! fails, and saves it in `proptest-regressions/` to rerun first next time.

use std::rc::Rc;

use proptest::prelude::*;
use rscript::ast::{BinOp, Expr, FnDef, UnaryOp};

// ---------------------------------------------------------------------------
// Generating programs
// ---------------------------------------------------------------------------

/// Names, including ones that start with keywords (`iffy`, `orange`,
/// `android`, `letter`, `fnord`) to catch keywords matched inside words.
fn name() -> impl Strategy<Value = String> {
    prop::sample::select(vec![
        "x", "y", "f", "len", "iffy", "fnord", "orange", "android", "letter", "then_",
    ])
    .prop_map(String::from)
}

fn bin_op() -> impl Strategy<Value = BinOp> {
    use BinOp::*;
    prop::sample::select(vec![
        Add, Sub, Mul, Div, Mod, Eq, Neq, Lt, Gt, Lte, Gte, And, Or, Concat,
    ])
}

/// Any expression the parser could produce. (Not `let`: that's a statement.)
fn expr() -> impl Strategy<Value = Expr> + Clone {
    let leaf = prop_oneof![
        // Numbers as the parser makes them: never negative (that's `-` applied
        // to a number), whole or with a fraction.
        (0u32..1000).prop_map(|n| Expr::Number(n.into())),
        (0u32..1000).prop_map(|n| Expr::Number(f64::from(n) / 8.0)),
        any::<bool>().prop_map(Expr::Boolean),
        // Strings with the characters that need care: quotes, backslashes,
        // `#` (not a comment in a string), newlines and tabs.
        "[a-z #\"\\\\\n\t]{0,6}".prop_map(Expr::Str),
        name().prop_map(Expr::Ident),
    ];
    leaf.prop_recursive(5, 48, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Expr::List),
            prop::collection::vec((name(), inner.clone()), 0..3).prop_map(Expr::Record),
            (inner.clone(), prop::collection::vec(inner.clone(), 0..3))
                .prop_map(|(f, args)| Expr::Call(Box::new(f), args)),
            (inner.clone(), bin_op(), inner.clone()).prop_map(|(l, op, r)| Expr::Binary(
                Box::new(l),
                op,
                Box::new(r)
            )),
            (
                prop::sample::select(vec![UnaryOp::Neg, UnaryOp::Not]),
                inner.clone()
            )
                .prop_map(|(op, e)| Expr::Unary(op, Box::new(e))),
            (inner.clone(), inner.clone(), inner.clone()).prop_map(|(c, t, e)| Expr::If(
                Box::new(c),
                Box::new(t),
                Box::new(e)
            )),
            (inner.clone(), name()).prop_map(|(e, field)| Expr::FieldAccess(Box::new(e), field)),
            (inner.clone(), inner.clone()).prop_map(|(e, i)| Expr::Index(Box::new(e), Box::new(i))),
            (prop::collection::vec(name(), 0..3), inner.clone())
                .prop_map(|(params, body)| Expr::Fn(Rc::new(FnDef { params, body }))),
            prop::collection::vec(statement(inner.clone()), 1..3).prop_map(Expr::Block),
        ]
    })
}

/// An expression, or a `let` of one.
fn statement(expr: impl Strategy<Value = Expr> + Clone) -> impl Strategy<Value = Expr> {
    prop_oneof![
        3 => expr.clone(),
        1 => (name(), expr).prop_map(|(name, value)| Expr::Let(name, Box::new(value))),
    ]
}

fn program() -> impl Strategy<Value = Vec<Expr>> {
    prop::collection::vec(statement(expr()), 1..4)
}

/// A program as source text, the way a person might write it.
fn source(program: &[Expr]) -> String {
    program
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

/// ASTs don't implement `PartialEq` (closures can't be compared), but their
/// debug output says everything about them.
fn same(a: &[Expr], b: &[Expr]) -> bool {
    format!("{a:?}") == format!("{b:?}")
}

// ---------------------------------------------------------------------------
// Properties
// ---------------------------------------------------------------------------

proptest! {
    /// Showing a program and parsing it back gives the same program, so what
    /// rscript shows (like a function's body) means what it says.
    #[test]
    fn showing_then_parsing_gives_the_same_program(program in program()) {
        let text = source(&program);
        match rscript::parser::parse(&text) {
            Ok(parsed) => prop_assert!(
                same(&parsed, &program),
                "{text}\nparsed back as:\n{}", source(&parsed)
            ),
            Err(e) => prop_assert!(false, "{text}\ndidn't parse: {e}"),
        }
    }

    /// Joining lines for history doesn't change what a program means, wherever
    /// the line breaks and comments are.
    #[test]
    fn to_one_line_keeps_the_meaning(
        program in program(),
        breaks in prop::collection::vec(0u8..4, 64),
    ) {
        // Break some lines at spaces, and comment some of those breaks.
        let mut breaks = breaks.into_iter().cycle();
        let text: String = source(&program)
            .chars()
            .map(|c| match (c, breaks.next()) {
                (' ', Some(0)) => "\n".to_string(),
                (' ', Some(1)) => " # a comment (with \"quotes\"\n".to_string(),
                (c, _) => c.to_string(),
            })
            .collect();
        let one_line = rscript::to_one_line(&text);
        prop_assert!(!one_line.contains('\n'), "{one_line:?}");
        match (rscript::parser::parse(&text), rscript::parser::parse(&one_line)) {
            (Ok(a), Ok(b)) => prop_assert!(same(&a, &b), "{text:?}\nbecame {one_line:?}"),
            (Err(_), Err(_)) => {}
            (a, b) => prop_assert!(false, "{text:?}\nbecame {one_line:?}\n{a:?}\n{b:?}"),
        }
    }

    /// Stopping a valid program partway, between words, gives input that is
    /// either complete or incomplete (so the REPL asks for more), never an
    /// error: the rest of the program would have fixed it.
    #[test]
    fn valid_programs_cut_short_are_incomplete(program in program()) {
        let text = source(&program);
        for (i, _) in text.match_indices(' ') {
            let prefix = &text[..i];
            prop_assert!(
                rscript::parser::parse(prefix).is_ok() || rscript::is_incomplete(prefix),
                "{prefix:?} is an error, but it's the start of {text:?}: {}",
                rscript::parser::parse(prefix).unwrap_err()
            );
        }
    }

    /// Nothing typed can crash the parser.
    #[test]
    fn parsing_never_panics(text in "[a-z0-9 (){}\\[\\],.:;+\\-*/%<>=!|\"#\\\\\n]{0,60}") {
        let _ = rscript::parser::parse(&text);
        let _ = rscript::is_incomplete(&text);
        let _ = rscript::open_string(&text);
        let _ = rscript::to_one_line(&text);
    }

    /// Nor any program crash the interpreter: errors are values, not panics.
    #[test]
    fn running_never_panics(program in program()) {
        let _ = rscript::run(&source(&program), &rscript::global_env());
    }
}
