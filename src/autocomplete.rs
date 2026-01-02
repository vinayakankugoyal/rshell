use std::{collections::HashSet, env, os::unix::fs::PermissionsExt, path::Path};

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

    fn longest_common_prefix(&self, strings: &HashSet<String>) -> String {
        if strings.is_empty() {
            return String::new();
        }
        let mut iter = strings.iter();
        let mut prefix = iter.next().unwrap().clone();
        for s in iter {
            while !s.starts_with(&prefix) {
                if prefix.is_empty() {
                    return String::new();
                }
                prefix.pop();
            }
        }
        prefix
    }

    fn find_in_dir<F>(
        &self,
        path: &str,
        prefix: Option<&str>,
        filter: F,
    ) -> Option<HashSet<String>>
    where
        F: Fn(&std::fs::Metadata) -> bool,
    {
        let dir = Path::new(path);
        if !dir.is_dir() {
            return None;
        }

        let mut found: HashSet<String> = HashSet::new();

        if let Ok(entries) = dir.read_dir() {
            for entry in entries {
                if let Ok(entry) = entry {
                    if let Ok(metadata) = entry.metadata() {
                        if filter(&metadata) {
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

        if found.len() > 1 {
            let lcp = self.longest_common_prefix(&found);
            let prefix_len = prefix.map_or(0, |p| p.len());
            if lcp.len() > prefix_len {
                let mut s = HashSet::new();
                s.insert(lcp);
                return Some(s);
            }
        }

        return Some(found);
    }

    fn find_nonexecutables_and_dirs(
        &self,
        path: &str,
        prefix: Option<&str>,
    ) -> Option<HashSet<String>> {
        self.find_in_dir(path, prefix, |m| {
            m.is_dir() || m.permissions().mode() & 0o100 == 0
        })
    }

    fn find_executables_and_dirs(
        &self,
        path: &str,
        prefix: Option<&str>,
    ) -> Option<HashSet<String>> {
        self.find_in_dir(path, prefix, |m| {
            m.is_dir() || m.permissions().mode() & 0o100 != 0
        })
    }

    fn complete_path_helper(&self, part: &str, executable: bool) -> Option<HashSet<String>> {
        let (dir, prefix_opt) = if part.starts_with("./") {
            ("./", part.strip_prefix("./"))
        } else if part.starts_with("/") {
            ("/", part.strip_prefix("/"))
        } else {
            return self.find_nonexecutables_and_dirs("./", Some(part));
        };

        if executable {
            return self.find_executables_and_dirs(dir, prefix_opt)
        } else {
            return self.find_nonexecutables_and_dirs(dir, prefix_opt)
        }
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
                    if let Some(res) = self.complete_path_helper(&command[0], true) {
                        return Some(res);
                    }

                    return self.match_command(&command[0]);
                }

                _ => {
                    if let Some(last_part) = command.last() {
                        return self.complete_path_helper(last_part, false);
                    }

                    return None;
                }
            },
        }
    }

    pub fn complete_space(&self) -> Option<HashSet<String>> {
        self.find_nonexecutables_and_dirs("./", None)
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
