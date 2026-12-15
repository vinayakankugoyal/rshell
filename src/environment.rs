//! The process environment as an rscript record, `env`, in both directions.
//!
//! Variables whose names end in `PATH` (`PATH`, `MANPATH`, ...) are lists of
//! directories instead of one `:`-separated string.

use std::{collections::HashMap, env};

use rscript::Value;

/// The environment as a record. Variables whose name or value isn't valid
/// UTF-8 can't be strings, so they're left out (and left alone by [`apply`]).
pub fn to_record() -> Value {
    from_vars(utf8_vars())
}

/// Makes the environment match `record`: sets what differs, removes what's
/// missing. Nothing changes if any part of `record` can't be a variable.
pub fn apply(record: &Value) -> Result<(), String> {
    let wanted = to_vars(record)?;
    let current: HashMap<String, String> = utf8_vars().collect();

    for (name, value) in &wanted {
        if current.get(name) != Some(value) {
            // SAFETY: `set_var`/`remove_var` are unsafe because another thread
            // reading the environment at the same time is undefined behavior.
            // The shell's other threads only read and write pipes.
            unsafe { env::set_var(name, value) };
        }
    }
    for name in current.keys() {
        if !wanted.contains_key(name) {
            // SAFETY: as above.
            unsafe { env::remove_var(name) };
        }
    }
    Ok(())
}

fn utf8_vars() -> impl Iterator<Item = (String, String)> {
    env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
}

fn is_path_list(name: &str) -> bool {
    name.ends_with("PATH")
}

/// Sorted by name: the OS keeps variables in no particular order.
fn from_vars(vars: impl Iterator<Item = (String, String)>) -> Value {
    let mut vars: Vec<_> = vars.collect();
    vars.sort();
    let fields = vars
        .into_iter()
        .map(|(name, value)| {
            let value = match is_path_list(&name) {
                true => Value::List(
                    value
                        .split(':')
                        .filter(|dir| !dir.is_empty())
                        .map(|dir| Value::Str(dir.to_string()))
                        .collect(),
                ),
                false => Value::Str(value),
            };
            (name, value)
        })
        .collect();
    Value::Record(fields)
}

/// What the variables should be, according to `record`.
fn to_vars(record: &Value) -> Result<HashMap<String, String>, String> {
    let Value::Record(fields) = record else {
        return Err(format!("env must be a record, not a {}", type_name(record)));
    };
    let mut vars = HashMap::new();
    for (name, value) in fields {
        // `set_var` panics on these, so catch them here with a proper message.
        if name.is_empty() || name.contains(['=', '\0']) {
            return Err(format!("env: {name:?} can't be a variable name"));
        }
        let text = match value {
            Value::List(items) => {
                let mut dirs = Vec::new();
                for item in items {
                    let dir = scalar(name, item)?;
                    dirs.push(match is_path_list(name) {
                        true => expand_tilde(&dir),
                        false => dir,
                    });
                }
                dirs.join(":")
            }
            other => scalar(name, other)?,
        };
        if text.contains('\0') {
            return Err(format!("env.{name}: values can't contain a NUL character"));
        }
        vars.insert(name.clone(), text);
    }
    Ok(vars)
}

/// A variable's value (or one item of a list) as text.
fn scalar(name: &str, value: &Value) -> Result<String, String> {
    match value {
        Value::Str(s) => Ok(s.clone()),
        Value::Number(_) | Value::Boolean(_) => Ok(value.to_string()),
        other => Err(format!("env.{name} can't be a {}", type_name(other))),
    }
}

/// Programs that search `PATH` don't understand `~`, so expand it here.
fn expand_tilde(dir: &str) -> String {
    match (dir.strip_prefix('~'), env::var("HOME")) {
        (Some(rest), Ok(home)) if rest.is_empty() || rest.starts_with('/') => home + rest,
        _ => dir.to_string(),
    }
}

fn type_name(value: &Value) -> &'static str {
    rscript::eval::type_name(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn path_variables_become_lists() {
        let record = from_vars(vars(&[("PATH", "/bin:/usr/bin"), ("EDITOR", "vim")]).into_iter());
        assert_eq!(
            record.to_string(),
            r#"{EDITOR: "vim", PATH: ["/bin", "/usr/bin"]}"#
        );
    }

    #[test]
    fn records_turn_back_into_variables() {
        let record = from_vars(vars(&[("PATH", "/bin:/usr/bin"), ("N", "1")]).into_iter());
        let back = to_vars(&record).unwrap();
        assert_eq!(back["PATH"], "/bin:/usr/bin");
        assert_eq!(back["N"], "1");
    }

    #[test]
    fn numbers_and_booleans_are_written_as_they_print() {
        let env = rscript::global_env();
        let record = rscript::run("{N: 3, DEBUG: true}", &env).unwrap();
        let vars = to_vars(&record).unwrap();
        assert_eq!((vars["N"].as_str(), vars["DEBUG"].as_str()), ("3", "true"));
    }

    #[test]
    fn rejects_what_cant_be_a_variable() {
        let env = rscript::global_env();
        let bad = |source: &str| to_vars(&rscript::run(source, &env).unwrap()).unwrap_err();
        assert_eq!(bad("5"), "env must be a record, not a number");
        assert_eq!(bad("{A: {b: 1}}"), "env.A can't be a record");
        assert_eq!(bad("{A: [[1]]}"), "env.A can't be a list");
    }
}
