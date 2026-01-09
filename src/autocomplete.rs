use std::io::Write;
use std::{collections::HashSet, env, os::unix::fs::PermissionsExt, path::Path, path::PathBuf};

use crate::tokenize;
pub struct Autocomplete {
    executables: Vec<(String, String)>,
    builtins: Vec<String>,
}

impl Autocomplete {
    pub fn new() -> Self {
        let mut res = Self {
            executables: Vec::new(),
            builtins: ["cd", "pwd", "type", "history", "echo", "exit", "path"].iter().map(|x| x.to_string()).collect::<Vec<String>>(),
        };

        res.sync_executables();

        return res;
    }

    fn sync_executables(&mut self) {
        self.executables.clear();
        for b in &self.builtins {
            self.executables.push((b.to_string(), String::from("")));
        }

        match env::var("PATH") {
            Ok(path) => {
                for dir in env::split_paths(&path) {
                    if let Ok(entries) = dir.read_dir() {
                        for entry in entries {
                            if let Ok(entry) = entry {
                                let mut is_executable = false;
                                if let Ok(file_type) = entry.file_type() {
                                    if file_type.is_file() {
                                        if let Ok(metadata) = entry.metadata() {
                                            if metadata.permissions().mode() & 0o100 != 0 {
                                                is_executable = true;
                                            }
                                        }
                                    } else if file_type.is_symlink() {
                                        if let Ok(metadata) = std::fs::metadata(entry.path()) {
                                            if metadata.is_file()
                                                && metadata.permissions().mode() & 0o100 != 0
                                            {
                                                is_executable = true;
                                            }
                                        }
                                    }
                                }

                                if is_executable {
                                    let file_name = entry.file_name().to_string_lossy().to_string();
                                    let file_path = entry.path().to_string_lossy().to_string();

                                    self.executables.push((file_name, file_path));
                                }
                            }
                        }
                    }
                }
            }
            Err(_) => {}
        }
    }

    pub fn showpath(&self, buf: &mut Vec<u8>) {
        let path = env::var("PATH").unwrap_or_default();
        for dir in env::split_paths(&path) {
            writeln!(buf, "{}", dir.as_os_str().to_string_lossy()).unwrap_or_default();
        }
    }

    pub fn removepaths(&mut self, buf: &mut Vec<u8>, paths: &[&str]) {
        let current_path = env::var("PATH").unwrap_or_default();
        let mut current_paths = env::split_paths(&current_path).collect::<Vec<_>>();
        for p in paths {
            current_paths.retain(|x| *x != PathBuf::from(p));
        }
        match env::join_paths(current_paths) {
            Ok(newpath) => {
                unsafe {
                    env::set_var("PATH", newpath);
                }
                self.sync_executables();
            },
            Err(e) => {
                writeln!(buf, "failed to add to PATH: {}", e).unwrap_or_default();
            }
        }
    }

    pub fn pushpath(&mut self, buf: &mut Vec<u8>, path: &str) {
        let current_path = env::var("PATH").unwrap_or_default();
        let mut current_paths = env::split_paths(&current_path).collect::<Vec<_>>();
        current_paths.insert(0, PathBuf::from(path));
        match env::join_paths(current_paths) {
            Ok(newpath) => {
                unsafe {
                    env::set_var("PATH", newpath);
                }
                self.sync_executables();
            },
            Err(e) => {
                writeln!(buf, "failed to add to PATH: {}", e).unwrap_or_default();
            }
        }
    }

    pub fn addpaths(&mut self, buf: &mut Vec<u8>, paths: &[&str]) {
        let current_path = env::var("PATH").unwrap_or_default();
        let mut current_paths = env::split_paths(&current_path).collect::<Vec<_>>();
        for p in paths.iter() {
            if !current_path.contains(p) {
                current_paths.push(PathBuf::from(p));
            }
        }
        match env::join_paths(current_paths) {
            Ok(newpath) => {
                unsafe {
                    env::set_var("PATH", newpath);
                }
                self.sync_executables();
            },
            Err(e) => {
                writeln!(buf, "failed to add to PATH: {}", e).unwrap_or_default();
            }
        }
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

    fn find_in_dir<F>(&self, path: &str, prefix: Option<&str>, filter: F) -> Option<HashSet<String>>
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
                            let mut name = entry.file_name().to_string_lossy().to_string();
                            if metadata.is_dir() {
                                name.push('/');
                            }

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
                found.clear();
                found.insert(lcp);
            }
        }

        if let Some(pre) = prefix{
            if found.len() == 1 {
                let options: Vec<&str> = found
                                            .iter()
                                            .map(|s| s.as_str())
                                            .collect();
            
                let found_prediction = options.join("");
                let remaining = found_prediction.strip_prefix(pre)?;
                if remaining.is_empty() {
                    return None;
                }
                found.clear();
                found.insert(remaining.to_string());
            }
        }

        return Some(found);
    }

    fn find_all(
        &self,
        path: &str,
        prefix: Option<&str>,
    ) -> Option<HashSet<String>> {
        self.find_in_dir(path, prefix, |_| {
            true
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
            ("./", Some(part))
        };

        if executable {
            match self.find_executables_and_dirs(dir, prefix_opt) {
                None => {
                    let mut part_copy = part.to_string();
                    if !part_copy.starts_with("./") && !part_copy.starts_with("/") {
                        part_copy.insert_str(0, "./");
                    }
                    // This won't fail because we add ./ above.
                    let match_idx = part_copy.rfind("/")?;
                    let dir_path = &part_copy[0..match_idx];
                    let prefix = &part_copy[match_idx+1..];
                    return self.find_executables_and_dirs(dir_path, Some(prefix));
                }
                Some(res) => {
                    if res.len() == 1 && res.contains(prefix_opt.unwrap_or_default()) {
                        let mut part_copy = part.to_string();
                        if !part_copy.starts_with("./") && !part_copy.starts_with("/") {
                            part_copy.insert_str(0, "./");
                        }
                        // This won't fail because we add ./ above.
                        let match_idx = part_copy.rfind("/")?;
                        let dir_path = &part_copy[0..match_idx];
                        let prefix = &part_copy[match_idx+1..];
                        return self.find_executables_and_dirs(dir_path, Some(prefix));
                    }
                    return  Some(res);
                }
            }
        } else {
            match self.find_all(dir, prefix_opt) {
                None => {
                    let mut part_copy = part.to_string();
                    if !part_copy.starts_with("./") && !part_copy.starts_with("/") {
                        part_copy.insert_str(0, "./");
                    }
                                            // This won't fail because we add ./ above.
                    let match_idx = part_copy.rfind("/")?;
                    let dir_path = &part_copy[0..match_idx];
                    let prefix = &part_copy[match_idx+1..];
                    return self.find_all(dir_path, Some(prefix));
                }
                Some(res) => {
                    if res.len() == 1 && res.contains(prefix_opt.unwrap_or_default()) {
                        let mut part_copy = part.to_string();
                        if !part_copy.starts_with("./") && !part_copy.starts_with("/") {
                            part_copy.insert_str(0, "./");
                        }
                        // This won't fail because we add ./ above.
                        let match_idx = part_copy.rfind("/")?;
                        let dir_path = &part_copy[0..match_idx];
                        let prefix = &part_copy[match_idx+1..];
                        return self.find_all(dir_path, Some(prefix));
                    }
                    return  Some(res);
                }
            }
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
        self.find_all("./", None)
    }

    fn match_command(&self, command: &str) -> Option<HashSet<String>> {
        let mut found: HashSet<String> = HashSet::new();
        for (e, _) in self.executables.iter() {
            if e.starts_with(&command) {
                found.insert(e.clone());
            }
        }
        if found.is_empty() {
            return None;
        }

        if found.len() == 1 {
            let options: Vec<&str> = found
                                            .iter()
                                            .map(|s| s.as_str())
                                            .collect();
            
                let found_prediction = options.join("");
                let remaining = found_prediction.strip_prefix(command)?;
                if remaining.is_empty() {
                    return None;
                }
                found.clear();
                found.insert(remaining.to_string());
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
        for exec in self.builtins.iter() {
            if command == exec {
                return true;
            }
        }

        return false;
    }
}
