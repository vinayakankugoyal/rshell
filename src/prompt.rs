use std::{env, fs, path::PathBuf};

pub fn prompt() -> String {
    let cwd = env::current_dir().unwrap_or_default();
    match get_git_prompt() {
        Some(git_branch) => {
            format!("[{} ({})]$", cwd.display(), git_branch)
        },
        None => {
            format!("[{}]$", cwd.display())
        }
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