//! Tests that run rscript source through the public API, like rshell will.

use rscript::{Error, ParseError, Value};

/// Runs `source` in a fresh global scope and returns the printed result.
fn run(source: &str) -> String {
    match rscript::run(source, &rscript::global_env()) {
        Ok(value) => value.to_string(),
        Err(e) => e.to_string(),
    }
}

#[test]
fn functions_can_call_themselves() {
    let fib = "let fib = fn(n) -> if n <= 1 then n else fib(n - 1) + fib(n - 2)";
    assert_eq!(run(&format!("{fib}; fib(15)")), "610");
}

#[test]
fn functions_can_call_ones_defined_after_them() {
    let source = "
        let is_even = fn(n) -> if n == 0 then true else is_odd(n - 1);
        let is_odd = fn(n) -> if n == 0 then false else is_even(n - 1);
        is_even(10)";
    assert_eq!(run(source), "true");
}

#[test]
fn closures_capture_their_scope() {
    let source = "
        let adder = fn(n) -> fn(x) -> x + n;
        let add2 = adder(2);
        add2(40)";
    assert_eq!(run(source), "42");
}

#[test]
fn deep_recursion_works() {
    let source = "let count = fn(n) -> if n == 0 then 0 else 1 + count(n - 1); count(9000)";
    assert_eq!(run(source), "9000");
}

#[test]
fn runaway_recursion_is_an_error_not_a_crash() {
    let env = rscript::global_env();
    let result = rscript::run("let forever = fn(n) -> forever(n + 1); forever(0)", &env);
    let Err(Error::Eval(e)) = result else {
        panic!("expected an error, got {result:?}");
    };
    assert!(e.to_string().contains("too much recursion"), "{e}");

    // The depth count was unwound, so normal calls still work afterwards.
    let result = rscript::run("let f = fn(n) -> n; f(1)", &env);
    assert_eq!(result.unwrap().to_string(), "1");
}

#[test]
fn blocks_evaluate_to_their_last_statement() {
    assert_eq!(run("{ let x = 1; let y = x + 1; x + y }"), "3");
    assert_eq!(run("{ 1; 2; }"), "2");
}

#[test]
fn block_lets_are_local() {
    assert_eq!(run("{ let x = 1; x }; x"), "error: undefined variable: x");
    assert_eq!(run("let x = 1; { let x = 2; x } + x"), "3");
}

#[test]
fn function_bodies_can_be_blocks() {
    let source = "
        let hyp = fn(a, b) -> {
            let square = fn(x) -> x * x;
            square(a) + square(b)
        };
        hyp(3, 4)";
    assert_eq!(run(source), "25");
}

#[test]
fn local_functions_can_recurse() {
    let source = "{ let go = fn(n) -> if n == 0 then \"done\" else go(n - 1); go(5) }";
    assert_eq!(run(source), "done");
}

#[test]
fn braces_are_records_when_they_have_fields() {
    assert_eq!(run("{}"), "{}");
    assert_eq!(run("{a: 1, b: \"x\"}"), "{a: 1, b: \"x\"}");
}

#[test]
fn top_level_lets_persist_between_runs() {
    let env = rscript::global_env();
    rscript::run("let dir = \"src\"", &env).unwrap();
    assert_eq!(rscript::run("dir", &env).unwrap().to_string(), "src");
}

#[test]
fn names_starting_with_keywords_are_names() {
    assert_eq!(run("let trueish = 1; let iffy = 2; trueish + iffy"), "3");
}

#[test]
fn empty_programs_are_nil() {
    assert_eq!(run(""), "nil");
    assert_eq!(run("  \n "), "nil");
}

#[test]
fn parse_errors_say_where() {
    let Err(Error::Parse(e)) = rscript::run("let x = 1;\nlet y = )", &rscript::global_env()) else {
        panic!("expected a parse error");
    };
    let expected = ParseError {
        line: 2,
        column: 1,
        near: "let y = )".to_string(),
    };
    assert_eq!(e, expected);
    assert_eq!(e.to_string(), "line 2, column 1: unexpected `let y = )`");
}

#[test]
fn example_file_runs() {
    let source = include_str!("../test.rsc");
    assert_eq!(run(source), "8");
}

/// Records host calls and keeps a counter, like a tiny shell would keep state.
struct CountingHost {
    count: f64,
}

impl rscript::Host for CountingHost {
    fn call(&mut self, name: &str, args: Vec<Value>) -> Result<Value, rscript::EvalError> {
        match (name, args.as_slice()) {
            ("bump", [Value::Number(by)]) => {
                self.count += by;
                Ok(Value::Number(self.count))
            }
            _ => Err(rscript::EvalError(format!("{name}: bad call"))),
        }
    }
}

#[test]
fn host_functions_reach_the_host_even_through_builtins() {
    let env = rscript::global_env();
    env.set("bump", Value::HostFn("bump".to_string()));
    let mut host = CountingHost { count: 0.0 };

    let result = rscript::run_with("map([1, 2, 3], fn(n) -> bump(n))", &env, &mut host);
    assert_eq!(result.unwrap().to_string(), "[1, 3, 6]");
    assert_eq!(host.count, 6.0);
}

#[test]
fn host_functions_without_a_host_are_errors() {
    let env = rscript::global_env();
    env.set("bump", Value::HostFn("bump".to_string()));
    assert_eq!(
        rscript::run("bump(1)", &env).unwrap_err().to_string(),
        "error: bump: not available here"
    );
}

#[test]
fn lines_splits_text_into_a_list() {
    assert_eq!(run("lines(\"a\nb\n\")"), "[\"a\", \"b\"]");
    assert_eq!(run("lines(\"\")"), "[]");
}
