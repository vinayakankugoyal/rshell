//! Tab completion for commands (from `$PATH` and builtins) and file paths.

use std::{
    collections::BTreeSet,
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use crate::builtins::BUILTINS;

pub struct Completion {
    /// The part of the line being completed (after the last `/`).
    /// Every candidate starts with this.
    pub partial: String,
    /// Sorted, deduplicated. Directories end with `/`.
    pub candidates: Vec<String>,
    /// Added after a single, complete (non-directory) match, like the space
    /// after a command name, or the `"` that closes a string.
    pub terminator: Option<char>,
}

/// What the line being completed is.
pub enum Context {
    /// A command line (command mode, or inside a `!-` block).
    Command,
    /// rscript, with the names currently defined.
    Script { names: Vec<String> },
}

const KEYWORDS: &[&str] = &[
    "and", "else", "false", "fn", "if", "let", "or", "then", "true",
];

/// Finds completions for what ends at the end of `line`.
pub fn complete(line: &str, context: &Context) -> Completion {
    let names = match context {
        Context::Command => return complete_command_line(line),
        Context::Script { names } => names,
    };
    // `!! cmd` is a command line, even in script mode.
    if let Some(command) = line.trim_start().strip_prefix("!!") {
        return complete_command_line(command);
    }

    // An odd number of quotes means we're inside a string: probably a path,
    // as in `files("sr`, or a command line, as in `sh("cat sr`. (rscript
    // strings have no escapes, so counting quotes works.)
    if line.matches('"').count() % 2 == 1 {
        let start = line
            .rfind(|c: char| c == '"' || c.is_whitespace())
            .map_or(0, |i| i + 1);
        let mut completion = complete_path_word(&line[start..], false);
        completion.terminator = Some('"');
        return completion;
    }

    let start = line
        .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
        .map_or(0, |i| i + c_len(line, i));
    let word = &line[start..];
    let candidates: BTreeSet<String> = names
        .iter()
        .map(String::as_str)
        .chain(KEYWORDS.iter().copied())
        .filter(|name| name.starts_with(word))
        .map(String::from)
        .collect();
    Completion {
        partial: word.to_string(),
        candidates: candidates.into_iter().collect(),
        terminator: None,
    }
}

/// The length of the character starting at byte `i` of `s`.
fn c_len(s: &str, i: usize) -> usize {
    s[i..].chars().next().map_or(1, char::len_utf8)
}

/// Finds completions for the word that ends at the end of a command line.
fn complete_command_line(line: &str) -> Completion {
    let word_start = line
        .rfind(|c: char| c.is_whitespace() || c == '|' || c == '>')
        .map_or(0, |i| i + 1);
    let word = &line[word_start..];
    let before = line[..word_start].trim_end();
    let is_command_position = before.is_empty() || before.ends_with('|');

    if is_command_position && !word.contains('/') {
        return Completion {
            candidates: complete_command(word),
            partial: word.to_string(),
            terminator: Some(' '),
        };
    }
    complete_path_word(word, is_command_position)
}

/// Completes `word` as a path, like `src/ma` → `src/main.rs`.
fn complete_path_word(word: &str, executables_only: bool) -> Completion {
    // Split "src/ma" into directory "src/" and partial name "ma".
    let (dir, partial) = match word.rfind('/') {
        Some(i) => (&word[..=i], &word[i + 1..]),
        None => ("", word),
    };
    Completion {
        candidates: complete_path(dir, partial, executables_only),
        partial: partial.to_string(),
        terminator: Some(' '),
    }
}

fn complete_command(prefix: &str) -> Vec<String> {
    let mut found: BTreeSet<String> = BUILTINS
        .iter()
        .filter(|b| b.starts_with(prefix))
        .map(|b| b.to_string())
        .collect();

    for dir in path_dirs() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(prefix) && is_executable(&entry.path()) {
                found.insert(name);
            }
        }
    }
    found.into_iter().collect()
}

fn complete_path(dir: &str, partial: &str, executables_only: bool) -> Vec<String> {
    let search_dir = match dir {
        "" => PathBuf::from("."),
        _ => expand_tilde(dir),
    };
    let Ok(entries) = fs::read_dir(&search_dir) else {
        return Vec::new();
    };

    let mut found = BTreeSet::new();
    for entry in entries.flatten() {
        let mut name = entry.file_name().to_string_lossy().into_owned();
        // Like bash, only show hidden files if the user typed the leading dot.
        if !name.starts_with(partial) || (name.starts_with('.') && !partial.starts_with('.')) {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            name.push('/');
        } else if executables_only && !is_executable(&path) {
            continue;
        }
        found.insert(name);
    }
    found.into_iter().collect()
}

fn expand_tilde(dir: &str) -> PathBuf {
    match (dir.strip_prefix("~/"), env::var_os("HOME")) {
        (Some(rest), Some(home)) => Path::new(&home).join(rest),
        _ => PathBuf::from(dir),
    }
}

pub fn path_dirs() -> Vec<PathBuf> {
    env::var_os("PATH")
        .map(|p| env::split_paths(&p).collect())
        .unwrap_or_default()
}

/// Looks up `name` in `$PATH`, like `which`.
pub fn find_in_path(name: &str) -> Option<PathBuf> {
    path_dirs()
        .into_iter()
        .map(|dir| dir.join(name))
        .find(|p| is_executable(p))
}

/// True for regular files (following symlinks) with any execute bit set.
fn is_executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub fn longest_common_prefix(items: &[String]) -> &str {
    let Some((first, rest)) = items.split_first() else {
        return "";
    };
    let mut prefix = first.as_str();
    for item in rest {
        while !item.starts_with(prefix) {
            // Drop the last *char* (not byte), so we never split a UTF-8 character.
            let mut chars = prefix.chars();
            chars.next_back();
            prefix = chars.as_str();
        }
    }
    prefix
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn common_prefix() {
        assert_eq!(longest_common_prefix(&strings(&["main.rs", "mod.rs"])), "m");
        assert_eq!(longest_common_prefix(&strings(&["abc", "abd", "ab"])), "ab");
        assert_eq!(longest_common_prefix(&strings(&["x", "y"])), "");
        assert_eq!(longest_common_prefix(&strings(&["only"])), "only");
        assert_eq!(longest_common_prefix(&strings(&["héllo", "hélp"])), "hél");
        assert_eq!(longest_common_prefix(&[]), "");
    }

    #[test]
    fn completes_builtins_in_command_position() {
        let c = complete("hist", &Context::Command);
        assert_eq!(c.partial, "hist");
        assert!(c.candidates.contains(&"history".to_string()));
    }

    #[test]
    fn completes_paths_relative_to_typed_directory() {
        // Run from the crate root, where `src/main.rs` exists.
        let c = complete("cat src/ma", &Context::Command);
        assert_eq!(c.partial, "ma");
        assert_eq!(c.candidates, ["main.rs"]);
    }

    #[test]
    fn directories_get_trailing_slash() {
        let c = complete("cd sr", &Context::Command);
        assert_eq!(c.candidates, ["src/"]);
    }

    fn script() -> Context {
        Context::Script {
            names: strings(&["files", "fib", "filter", "dir"]),
        }
    }

    #[test]
    fn script_mode_completes_names_and_keywords() {
        let c = complete("map(fi", &script());
        assert_eq!(c.partial, "fi");
        assert_eq!(c.candidates, ["fib", "files", "filter"]);
        assert_eq!(complete("1 + d", &script()).candidates, ["dir"]);
        assert_eq!(complete("le", &script()).candidates, ["let"]);
        assert_eq!(c.terminator, None);
    }

    #[test]
    fn script_mode_completes_paths_inside_strings() {
        let c = complete("sh(\"cat src/ma", &script());
        assert_eq!(c.candidates, ["main.rs"]);

        let c = complete("files(\"src/ma", &script());
        assert_eq!(c.partial, "ma");
        assert_eq!(c.candidates, ["main.rs"]);
        assert_eq!(c.terminator, Some('"'));
    }

    #[test]
    fn script_mode_completes_commands_after_bang_bang() {
        let c = complete("!! hist", &script());
        assert!(c.candidates.contains(&"history".to_string()));
        assert_eq!(c.terminator, Some(' '));
    }
}
