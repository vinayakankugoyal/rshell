use std::{collections::HashSet, env, os::unix::fs::PermissionsExt, path::Path};

use crossterm::execute;

use crate::tokenize;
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
                                    if !metadata.is_file() && !metadata.is_symlink() {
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

    fn find_nonexecutables_and_dirs(
        &self,
        path: &str,
        prefix: Option<&str>,
    ) -> Option<HashSet<String>> {
        let dir = Path::new(path);
        if !dir.is_dir() {
            return None;
        }

        let mut found: HashSet<String> = HashSet::new();

        if let Ok(entries) = dir.read_dir() {
            for entry in entries {
                if let Ok(entry) = entry {
                    if let Ok(metadata) = entry.metadata() {
                        if metadata.is_dir() || metadata.permissions().mode() & 0o100 == 0 {
                            let name = entry.file_name().to_string_lossy().to_string();

                            match prefix {
                                None => {
                                    found.insert(name);
                                }
                                Some(p) => {
                                    if name.starts_with(p) {
                                        found.insert(name);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if found.is_empty() {
            return None;
        }

        return Some(found);
    }

    fn find_executables_and_dirs(
        &self,
        path: &str,
        prefix: Option<&str>,
    ) -> Option<HashSet<String>> {
        let dir = Path::new(path);
        if !dir.is_dir() {
            return None;
        }

        let mut found: HashSet<String> = HashSet::new();

        if let Ok(entries) = dir.read_dir() {
            for entry in entries {
                if let Ok(entry) = entry {
                    if let Ok(metadata) = entry.metadata() {
                        if metadata.is_dir() || metadata.permissions().mode() & 0o100 != 0 {
                            let name = entry.file_name().to_string_lossy().to_string();

                            match prefix {
                                None => {
                                    found.insert(name);
                                }
                                Some(p) => {
                                    if name.starts_with(p) {
                                        found.insert(name);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if found.is_empty() {
            return None;
        }

        return Some(found);
    }

    pub fn complete_commandset(
        &self,
        command_set: &tokenize::CommandSet,
    ) -> Option<HashSet<String>> {
        match command_set.commands.last() {
            None => return None,
            Some(command) => match command.len() {
                0 => {
                    return None;
                }

                1 => {
                    if command[0] == "./" {
                        return self.find_executables_and_dirs("./", None);
                    }

                    if command[0] == "/" {
                        return self.find_executables_and_dirs("/", None);
                    }

                    if command[0].starts_with("./") {
                        return self.find_executables_and_dirs("./", command[0].strip_prefix("./"));
                    }

                    if command[0].starts_with("/") {
                        return self.find_executables_and_dirs("/", command[0].strip_prefix("/"));
                    }

                    return self.match_command(&command[0]);
                }

                _ => {
                    if let Some(last_part) = command.last() {
                        if last_part == "./" {
                            return self.find_nonexecutables_and_dirs("./", None);
                        }

                        if last_part == "/" {
                            return self.find_nonexecutables_and_dirs("/", None);
                        }

                        if last_part.starts_with("./") {
                            return self
                                .find_nonexecutables_and_dirs("./", last_part.strip_prefix("./"));
                        }

                        if last_part.starts_with("/") {
                            return self
                                .find_nonexecutables_and_dirs("/", last_part.strip_prefix("/"));
                        }
                    }

                    return None;
                }
            },
        }
    }

    pub fn match_command(&self, command: &str) -> Option<HashSet<String>> {
        let mut found: HashSet<String> = HashSet::new();
        for (e, _) in self.executables.iter() {
            if e.starts_with(&command) {
                found.insert(e.clone());
            }
        }
        if found.is_empty() {
            return None;
        }
        return Some(found);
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
