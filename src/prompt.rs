use std::{
    env, fmt, fs,
    path::{Path, PathBuf},
};

use crossterm::style::{Color, Stylize};

use crate::shell::Mode;

const ARROW: &str = "\u{E0B0}"; // Powerline separator
const BRANCH_ICON: &str = "\u{E0A0}"; // Powerline branch symbol

pub struct Prompt {
    text: String,
    /// Number of terminal columns the prompt takes up (escape codes excluded).
    pub width: usize,
}

impl fmt::Display for Prompt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl Prompt {
    pub fn current(mode: Mode) -> Self {
        let mut prompt = Prompt {
            text: String::new(),
            width: 0,
        };
        let dir_bg = Color::Blue;

        let (symbol, mode_bg) = match mode {
            Mode::Script => ("λ", Color::Green),
            Mode::Command => ("$", Color::Yellow),
        };
        prompt.segment(&format!(" {symbol} "), Color::Black, mode_bg);
        prompt.segment(ARROW, mode_bg, dir_bg);

        let dir = format!(" {} ", display_cwd());
        prompt.segment(&dir, Color::Black, dir_bg);

        match git_head() {
            Some(head) => {
                let git_bg = Color::Magenta;
                prompt.segment(ARROW, dir_bg, git_bg);
                prompt.segment(&format!(" {BRANCH_ICON} {head} "), Color::Black, git_bg);
                prompt.segment(ARROW, git_bg, Color::Reset);
            }
            None => prompt.segment(ARROW, dir_bg, Color::Reset),
        }
        prompt
    }

    /// Shown while reading more lines of unfinished input.
    pub fn continuation() -> Self {
        let mut prompt = Prompt {
            text: String::new(),
            width: 0,
        };
        prompt.segment("  ... ", Color::DarkGrey, Color::Reset);
        prompt
    }

    fn segment(&mut self, text: &str, fg: Color, bg: Color) {
        self.text.push_str(&text.with(fg).on(bg).to_string());
        // `.len()` would count bytes; the terminal cares about characters.
        self.width += text.chars().count();
    }
}

/// The current directory, with `$HOME` shown as `~`.
fn display_cwd() -> String {
    let cwd = env::current_dir().unwrap_or_default();
    if let Some(home) = env::var_os("HOME") {
        // `strip_prefix` compares whole path components, so `/home/vg2` is not
        // treated as being inside `/home/vg`.
        if let Ok(rest) = cwd.strip_prefix(&home) {
            return Path::new("~").join(rest).display().to_string();
        }
    }
    cwd.display().to_string()
}

/// The checked-out branch name, or a short commit hash if HEAD is detached.
fn git_head() -> Option<String> {
    let git_dir = find_git_dir()?;
    let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    match head.strip_prefix("ref: ") {
        Some(reference) => Some(reference.trim_start_matches("refs/heads/").to_string()),
        None => Some(head.chars().take(7).collect()),
    }
}

fn find_git_dir() -> Option<PathBuf> {
    let cwd = env::current_dir().ok()?;
    cwd.ancestors()
        .map(|dir| dir.join(".git"))
        .find(|git| git.is_dir())
}
