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

/// Each way of nesting: `(((1)))`, `[[[1]]]`, `1 + 1 + 1`, `---1`,
/// `f()()()` and `x |> f |> f`, `levels` deep.
fn nested(levels: usize) -> Vec<(&'static str, String)> {
    let n = levels;
    vec![
        ("parens", format!("{}1{}", "(".repeat(n), ")".repeat(n))),
        ("lists", format!("len({}1{})", "[".repeat(n), "]".repeat(n))),
        ("chain", format!("1{}", " + 1".repeat(n))),
        ("unary", format!("{}1", "-".repeat(n))),
        (
            "calls",
            format!("let f = fn() -> f; f{}; 1", "()".repeat(n)),
        ),
        (
            "pipes",
            format!("let f = fn(x) -> x; 1{}", " |> f".repeat(n)),
        ),
    ]
}

#[test]
fn deep_nesting_works_up_to_the_limit() {
    // Runs on a test thread, whose stack is a quarter the size of the main
    // thread's: the parser and evaluator grow their stacks when they need to.
    for (shape, source) in nested(rscript::parser::MAX_NESTING - 10) {
        let result = run(&source);
        assert!(!result.contains("error"), "{shape}: {result}");
    }
}

#[test]
fn deeper_nesting_is_an_error_not_a_crash() {
    for (shape, source) in nested(100_000) {
        let result = run(&source);
        assert!(
            result.contains("expected less nesting (1000 levels at most)"),
            "{shape}: {}",
            result.lines().next().unwrap_or_default()
        );
    }
    // The nesting count was unwound, so parsing works normally afterwards.
    assert_eq!(run("((1))"), "1");
}

#[test]
fn range_refuses_to_make_huge_lists() {
    assert_eq!(run("len(range(1000000))"), "1000000");
    assert_eq!(
        run("range(10000000000)"),
        "error: range: too many numbers (at most 1000000)"
    );
    assert_eq!(run("range(-5, 5)"), "[-5, -4, -3, -2, -1, 0, 1, 2, 3, 4]");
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
fn parse_errors_point_at_the_mistake() {
    let Err(Error::Parse(e)) = rscript::run("let x = 1;\nlet y = )", &rscript::global_env()) else {
        panic!("expected a parse error");
    };
    let expected = ParseError {
        line: 2,
        column: 9,
        expected: vec!["an expression".to_string()],
        found: Some(")".to_string()),
        source_line: "let y = )".to_string(),
    };
    assert_eq!(e, expected);
    assert_eq!(
        e.to_string(),
        "line 2, column 9: expected an expression, found `)`\n  let y = )\n          ^"
    );
}

/// Just the first line of the parse error for `source`.
fn parse_error(source: &str) -> String {
    match rscript::run(source, &rscript::global_env()) {
        Err(Error::Parse(e)) => e.to_string().lines().next().unwrap().to_string(),
        other => panic!("expected a parse error, got {other:?}"),
    }
}

#[test]
fn parse_errors_say_what_was_expected() {
    let cases = [
        (
            "fib(1 +)",
            "line 1, column 8: expected an expression, found `)`",
        ),
        (
            "f(1, 2",
            "line 1, column 7: expected `)`, but the input ended",
        ),
        (
            "[1, 2",
            "line 1, column 6: expected `]`, but the input ended",
        ),
        (
            "if x then 1",
            "line 1, column 12: expected `else`, but the input ended",
        ),
        (
            "if x 1 else 2",
            "line 1, column 6: expected `then`, found `1`",
        ),
        ("fn(a) a", "line 1, column 7: expected `->`, found `a`"),
        (
            "fn(a, 1) -> a",
            "line 1, column 7: expected a parameter name, found `1`",
        ),
        ("let = 1", "line 1, column 5: expected a name, found `=`"),
        ("let x 1", "line 1, column 7: expected `=`, found `1`"),
        (
            "let x == 1",
            "line 1, column 8: expected an expression, found `=`",
        ),
        (
            "r.",
            "line 1, column 3: expected a field name, but the input ended",
        ),
        (
            "1.",
            "line 1, column 3: expected a digit after `.`, but the input ended",
        ),
        ("{a: 1, b 2}", "line 1, column 10: expected `:`, found `2`"),
        (
            "\"abc",
            "line 1, column 5: expected `\"` to end the string, but the input ended",
        ),
        (
            "let x = 1 let y = 2",
            "line 1, column 11: expected `;`, found `let`",
        ),
        (
            "{ 1 2 }",
            "line 1, column 5: expected `;` or `}`, found `2`",
        ),
    ];
    for (source, message) in cases {
        assert_eq!(parse_error(source), message, "for {source:?}");
    }
}

#[test]
fn parse_errors_ignore_comments_but_show_them() {
    let Err(Error::Parse(e)) = rscript::run("1 + # comment\n  * 2", &rscript::global_env()) else {
        panic!("expected a parse error");
    };
    assert_eq!(
        e.to_string(),
        "line 2, column 3: expected an expression, found `*`\n    * 2\n    ^"
    );
}

#[test]
fn keywords_are_whole_words() {
    // These start with `fn`, `if` and `or`, but are names.
    assert_eq!(run("let fnord = fn(x) -> x; fnord(1)"), "1");
    assert_eq!(run("let iffy = 2; iffy"), "2");
    assert_eq!(run("let orange = 3; orange or 0"), "3");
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
fn help_lists_every_builtin_whole() {
    let env = rscript::global_env();
    let help = rscript::run("help()", &env).unwrap();
    let rscript::Value::List(entries) = &help else {
        panic!("help() should be a list, got {help}");
    };
    assert_eq!(entries.len(), rscript::BUILTINS.len());
    for doc in rscript::BUILTINS {
        assert!(
            env.get(doc.name).is_some(),
            "{} has docs but isn't defined",
            doc.name
        );
    }
    // The table shows every usage and description without cutting it short.
    let table = rscript::table(&help).unwrap();
    assert!(
        !table.contains('…'),
        "help() table cuts something off:\n{table}"
    );
    assert!(table.starts_with("name"), "{table}");
}

#[test]
fn help_finds_one_function_by_name_or_value() {
    let expected = "{name: \"map\", usage: \"map(list, f)\", \
                    description: \"A list of f(item) for each item\"}";
    assert_eq!(run("help(\"map\")"), expected);
    assert_eq!(run("help(map)"), expected);
    assert_eq!(run("help(\"nope\")"), "error: help: no function named nope");
    assert_eq!(run("help(1)"), "error: usage: help() or help(name)");
}

#[test]
fn help_includes_the_hosts_functions_in_order() {
    struct DocHost;
    impl rscript::Host for DocHost {
        fn call(&mut self, _: &str, _: Vec<Value>) -> Result<Value, rscript::EvalError> {
            unreachable!()
        }
        fn docs(&self) -> &[rscript::Doc] {
            const DOCS: &[rscript::Doc] = &[rscript::Doc::new("cd", "cd(dir)", "Change directory")];
            DOCS
        }
    }
    let env = rscript::global_env();
    let names = rscript::run_with("map(help(), fn(f) -> f.name)", &env, &mut DocHost).unwrap();
    let rscript::Value::List(names) = names else {
        panic!("expected a list");
    };
    let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    assert!(names.contains(&"cd".to_string()), "{names:?}");
    assert!(names.is_sorted(), "{names:?}");
}

#[test]
fn usage_errors_come_from_the_docs() {
    assert_eq!(
        run("split(\"a\")"),
        "error: usage: split(string, separator)"
    );
    assert_eq!(
        run("contains(1, 2)"),
        "error: usage: contains(string_or_list, x)"
    );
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

#[test]
fn pipes_pass_the_left_side_as_the_first_argument() {
    assert_eq!(
        run("range(1, 6) |> filter(fn(n) -> n % 2) |> map(fn(n) -> n * 10)"),
        "[10, 30, 50]"
    );
    assert_eq!(run("\"  hi  \" |> trim"), "hi");
    assert_eq!(
        run("let add = fn(a, b) -> a + b; 1 |> add(2) |> add(3)"),
        "6"
    );
}

#[test]
fn strings_have_escapes() {
    assert_eq!(run(r#"len("a\"b\\c\n")"#), "6");
    assert_eq!(run(r#"["say \"hi\"\n"]"#), r#"["say \"hi\"\n"]"#);
    assert_eq!(
        run(r#""C:\dir""#),
        r"C:\dir",
        "unknown escapes stay as written"
    );
}

#[test]
fn comments_are_ignored() {
    assert_eq!(run("# a comment\n1 + # another\n2"), "3");
    assert_eq!(run("\"# not a comment\""), "# not a comment");
}

#[test]
fn negative_indexes_count_from_the_end() {
    assert_eq!(run("[10, 20, 30][-1]"), "30");
    assert_eq!(run("[10, 20, 30][-3]"), "10");
    assert_eq!(run("[10, 20, 30][-4]"), "error: index -4 out of range");
    assert_eq!(run("[10, 20, 30][0.5]"), "error: index 0.5 out of range");
}

#[test]
fn each_calls_f_for_every_item_and_returns_nil() {
    let env = rscript::global_env();
    env.set("bump", Value::HostFn("bump".to_string()));
    let mut host = CountingHost { count: 0.0 };
    let result = rscript::run_with("[1, 2, 3] |> each(bump)", &env, &mut host);
    assert_eq!(result.unwrap().to_string(), "nil");
    assert_eq!(host.count, 6.0);
    assert_eq!(run("each(1, println)"), "error: usage: each(list, f)");
}

#[test]
fn filter_uses_the_same_truthiness_as_if() {
    assert_eq!(run("filter([0, 1, 2], fn(n) -> n)"), "[1, 2]");
    assert_eq!(run("filter([\"\", \"a\", \"\"], fn(s) -> s)"), "[\"a\"]");
}

#[test]
fn len_counts_characters() {
    assert_eq!(run("len(\"café\")"), "4");
}

#[test]
fn concat_merges_records_and_joins_strings() {
    assert_eq!(run("{a: 1, b: 2} ++ {b: 3, c: 4}"), "{a: 1, b: 3, c: 4}");
    assert_eq!(run("\"ab\" ++ \"cd\""), "abcd");
}

#[test]
fn string_functions() {
    assert_eq!(
        run("split(\"a,b,,c\", \",\")"),
        "[\"a\", \"b\", \"\", \"c\"]"
    );
    assert_eq!(run("join([\"a\", 1, true], \"-\")"), "a-1-true");
    assert_eq!(run("contains(\"hello\", \"ell\")"), "true");
    assert_eq!(run("contains([1, 2], 3)"), "false");
    assert_eq!(
        run("starts_with(\"main.rs\", \"main\") and ends_with(\"main.rs\", \".rs\")"),
        "true"
    );
    assert_eq!(run("replace(\"a-b-c\", \"-\", \"+\")"), "a+b+c");
    assert_eq!(
        run("split(\"x\", \"\")"),
        "error: usage: split(string, separator)"
    );
}

#[test]
fn range_counts_up_to_but_not_including_the_end() {
    assert_eq!(run("range(3)"), "[0, 1, 2]");
    assert_eq!(run("range(2, 5)"), "[2, 3, 4]");
    assert_eq!(run("range(5, 2)"), "[]");
}

#[test]
fn input_that_stops_partway_is_incomplete() {
    use rscript::is_incomplete;
    for source in [
        "f(1, [2",
        "\"a(b",
        "let f = fn() -> {",
        "let greet = fn(name) ->",
        "let x =",
        "1 +",
        "if x then",
        "if x then 1 else",
        "xs |>",
        "let",
        "1 + # a comment, then the line ends",
        "let r = {x: 1,", // Found by the property tests.
    ] {
        assert!(is_incomplete(source), "{source:?} should be incomplete");
    }
    for source in [
        "",
        "f(1, [2])",
        "\"a\\\"b\"",   // An escaped quote doesn't end the string.
        "x # (comment", // Neither do brackets in comments open anything.
        "(1 + ) + (2",  // A mistake before the end is an error now...
        "let 5 = ",     // ...however the input ends.
        "1 +\n  2",
    ] {
        assert!(!is_incomplete(source), "{source:?} shouldn't be incomplete");
    }
}

#[test]
fn open_string_finds_an_unclosed_string() {
    use rscript::open_string;
    assert_eq!(open_string("f(\"a(b"), Some(3));
    assert_eq!(open_string("f(\"a\\\"b"), Some(3)); // Escaped quote.
    assert_eq!(open_string("f(\"a\")"), None);
    assert_eq!(open_string("x # \"comment"), None);
}

#[test]
fn to_one_line_keeps_the_meaning() {
    use rscript::to_one_line;
    assert_eq!(to_one_line("1 +\n  2"), "1 + 2");
    assert_eq!(
        to_one_line("let f = fn(x) -> {  # double it\n  x * 2\n}"),
        "let f = fn(x) -> { x * 2 }"
    );
    assert_eq!(
        to_one_line("\"say \\\"hi\n  there\\\"\""),
        "\"say \\\"hi\\n  there\\\"\""
    );
    // And the joined line really does evaluate the same.
    let source = "let s = \"a\n b\";  # comment\nlen(s)";
    assert_eq!(run(source), run(&to_one_line(source)));
}

#[test]
fn records_keep_the_order_fields_were_written_in() {
    assert_eq!(run("{b: 1, a: 2, c: 3}"), "{b: 1, a: 2, c: 3}");
    assert_eq!(run("keys({b: 1, a: 2, c: 3})"), "[\"b\", \"a\", \"c\"]");
    // Merging updates a field in place, and adds new ones at the end.
    assert_eq!(run("{b: 1, a: 2} ++ {z: 0, b: 9}"), "{b: 9, a: 2, z: 0}");
}

fn show(source: &str) -> String {
    rscript::show(&rscript::run(source, &rscript::global_env()).unwrap())
}

#[test]
fn lists_of_records_show_as_tables() {
    let source = r#"[{name: "a.txt", size: 6}, {name: "notes", size: 12000, tag: "x"}]"#;
    let expected = "\
name    size  tag
─────  ─────  ───
a.txt      6
notes  12000  x";
    assert_eq!(show(source), expected);
}

#[test]
fn table_cells_stay_on_one_line_and_stay_short() {
    let long = "a".repeat(50);
    let shown = show(&format!(
        "[{{text: \"{long}\"}}, {{text: \"two\\nlines\"}}]"
    ));
    let lines: Vec<&str> = shown.lines().collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[2], format!("{}…", "a".repeat(39)));
    assert_eq!(lines[3], "two\\nlines");
}

#[test]
fn everything_else_shows_as_it_prints() {
    assert_eq!(show("[1, 2]"), "[1, 2]");
    assert_eq!(show("[]"), "[]");
    assert_eq!(show("[{a: 1}, 2]"), "[{a: 1}, 2]");
    assert_eq!(show("[{}]"), "[{}]");
    assert_eq!(show("{a: [{b: 1}]}"), "{a: [{b: 1}]}");
}
