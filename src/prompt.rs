use std::{env, fmt, fs, path::PathBuf};
use crossterm::style::{Color, Stylize, ResetColor};

#[derive(Clone)]
pub struct Prompt {
    pub value: String,
    pub length: usize,
}

impl fmt::Display for Prompt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.value)
    }
}

pub fn prompt() -> Prompt {
    let mut visible_len = 0;
    let mut prompt_str = String::new();

    let cwd = env::current_dir().unwrap_or_default();
    let home = env::var("HOME").unwrap_or_default();
    
    let cwd_str = cwd.display().to_string();
    let path_str = if !home.is_empty() && cwd_str.starts_with(&home) {
        cwd_str.replace(&home, "~")
    } else {
        cwd_str
    };

    // Segment 1: Directory
    let dir_bg = Color::Blue;
    let dir_fg = Color::Black;
    
    prompt_str.push_str(&format!("{}", crossterm::style::style(format!(" {} ", path_str)).with(dir_fg).on(dir_bg)));
    visible_len += path_str.len() + 2; // " " + path + " "

    // Segment 2: Git (if exists)
    if let Some(git_branch) = get_git_prompt() {
        // Transition from Dir to Git
        let git_bg = Color::Magenta;
        let git_fg = Color::Black;
        
        // Arrow from Dir to Git
        prompt_str.push_str(&format!("{}", crossterm::style::style("\u{E0B0}").with(dir_bg).on(git_bg)));
        visible_len += 1;

        prompt_str.push_str(&format!("{}", crossterm::style::style(format!("  {} ", git_branch)).with(git_fg).on(git_bg)));
        visible_len += git_branch.len() + 4; // " " + symbol + " " + branch + " "

        // End arrow
        prompt_str.push_str(&format!("{}", crossterm::style::style("\u{E0B0}").with(git_bg)));
        visible_len += 1;
    } else {
        // End arrow from Dir
        prompt_str.push_str(&format!("{}", crossterm::style::style("\u{E0B0}").with(dir_bg)));
        visible_len += 1;
    }

    prompt_str.push_str(&format!("{}", ResetColor));

    Prompt {
        value: prompt_str,
        length: visible_len,
    }
}

fn get_ref(dir: &PathBuf) -> Option<String> {
    match fs::read_to_string(dir.join("HEAD").as_path()) {
        Ok(git_ref) => {
            if git_ref.starts_with("ref:") {
                return Some(git_ref.replace("ref: refs/heads/", "").trim().to_string());
            }
            return None;
        },
        Err(_) => return None
    }
}

fn get_git_prompt() -> Option<String> {
    let mut current_directory = env::current_dir().unwrap_or_default();

    loop {
        let target_dir = current_directory.join(".git");

        if target_dir.is_dir() {
            return get_ref(&target_dir)
        }

        match current_directory.parent() {
            None => return None,
            Some(parent) => {
                current_directory = parent.to_path_buf();
            }
        }
    }
    
}