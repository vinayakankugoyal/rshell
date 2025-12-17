use std::{collections::HashSet, env, os::unix::fs::PermissionsExt};
pub struct Autocomplete {
    executables: Vec<(String, String)>,
}

impl Autocomplete {
    pub fn new() -> Self {
        let mut executables: Vec<(String, String)> = Vec::new();

        for exec in ["cd", "pwd", "type", "history", "echo", "exit"] {
            executables.push((exec.to_string(), String::from("")));
        }

        match env::var("PATH") {
            Ok(path) => {
                for dir in env::split_paths(&path) {
                    if let Ok(entries) = dir.read_dir() {
                        for entry in entries {
                            if let Ok(entry) = entry {
                                if let Ok(metadata) = entry.metadata() {
                                    if !metadata.is_file() {
                                        continue;
                                    }

                                    if metadata.permissions().mode() & 0o100 == 0 {
                                        continue;
                                    }

                                    let file_name = entry.file_name().to_string_lossy().to_string();
                                    let file_path = entry.path().to_string_lossy().to_string();

                                    executables.push((file_name, file_path));
                                }
                            }
                        }
                    }
                }
            }
            Err(_) => {}
        }
        return Self {
            executables: executables,
        };
    }

    pub fn match_command(&self, command: &str) -> HashSet<String> {
        let mut found: HashSet<String> = HashSet::new();
        for (e, _) in self.executables.iter() {
            if e.starts_with(&command) {
                found.insert(e.clone());
            }
        }
        return found;
    }

    pub fn get_path(&self, command: &str) -> Option<String> {
        for (e, p) in self.executables.iter() {
            if e == command {
                return Some(p.clone());
            }
        }
        return None;
    }

    pub fn is_builtin(&self, command: &str) -> bool {
        for exec in ["cd", "pwd", "type", "history", "echo", "exit"] {
            if command == exec {
                return true;
            }
        }

        return false;
    }
}
