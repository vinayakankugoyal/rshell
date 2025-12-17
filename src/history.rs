use std::{
    env,
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, BufWriter, Write},
};

pub struct History {
    file: Option<String>,
    history: Vec<String>,
    append_idx: usize,
    arrow_idx: Option<usize>,
}

impl History {
    pub fn new() -> Self {
        let mut history: Vec<String> = Vec::new();
        match env::var("HISTFILE") {
            Ok(hist_file) => {
                if let Ok(file) = File::open(&hist_file) {
                    let file_reader = BufReader::new(file);
                    for line in file_reader.lines() {
                        let line = line.unwrap_or_default();
                        if line.is_empty() {
                            break;
                        }

                        history.push(line);
                    }
                }
                let history_length = history.len();
                return Self {
                    file: Some(hist_file),
                    history: history,
                    append_idx: history_length,
                    arrow_idx: None,
                };
            }
            Err(_) => {
                return Self {
                    file: None,
                    history: history,
                    append_idx: 0,
                    arrow_idx: None,
                };
            }
        }
    }

    pub fn push(&mut self, command: &str) {
        self.history.push(command.to_string());
    }

    pub fn show(&mut self, buf: &mut Vec<u8>) {
        for (i, h) in self.history.iter().enumerate() {
            write!(buf, "{} {}\r\n", i, h).unwrap_or_default();
        }
    }

    pub fn show_n(&mut self, n: usize, buf: &mut Vec<u8>) {
        if n > self.history.len() {
            for (i, h) in self.history.iter().enumerate() {
                write!(buf, "{} {}\r\n", i, h).unwrap_or_default();
            }
        } else {
            let start_idx = self.history.len() - n;
            for i in start_idx..self.history.len() {
                write!(buf, "{} {}\r\n", i, self.history[i]).unwrap_or_default();
            }
        }
    }

    pub fn append(&mut self) {
        match &self.file {
            None => {
                return;
            }
            Some(hist_file) => {
                if let Ok(file) = OpenOptions::new().append(true).open(&hist_file) {
                    let mut writer = BufWriter::new(file);
                    for h in &self.history[self.append_idx..] {
                        writeln!(writer, "{}", h).unwrap();
                    }
                    writer.flush().unwrap();
                    self.append_idx = self.history.len();
                }
            }
        }
    }

    pub fn append_file(&mut self, file_name: &str) {
        if self.history.len() == self.append_idx {
            return;
        }
        if let Ok(file) = OpenOptions::new().append(true).open(file_name) {
            let mut writer = BufWriter::new(file);
            for h in &self.history[self.append_idx..] {
                writeln!(writer, "{}", h).unwrap();
            }
            writer.flush().unwrap();
            self.append_idx = self.history.len();
        }
    }

    pub fn read_file(&mut self, file_name: &str) {
        if let Ok(file) = File::open(file_name) {
            let file_reader = BufReader::new(file);
            for line in file_reader.lines() {
                let line = line.unwrap_or_default();
                if line.is_empty() {
                    break;
                }

                self.history.push(line);
            }
        }
    }

    pub fn write_file(&mut self, file_name: &str) {
        if let Ok(file) = File::create(file_name) {
            let mut writer = BufWriter::new(file);
            for h in self.history.iter() {
                writeln!(writer, "{}", h).unwrap();
            }
            writer.flush().unwrap();
        }
    }

    pub fn move_up(&mut self) -> Option<String> {
        if self.history.is_empty() {
            return None;
        }

        match self.arrow_idx {
            None => {
                let idx = self.history.len() - 1;
                let command = self.history[idx].clone();
                self.arrow_idx = Some(idx);
                return Some(command);
            }
            Some(prev_idx) => {
                if prev_idx > 0 {
                    let idx = prev_idx - 1;
                    self.arrow_idx = Some(idx);
                    let command = self.history[idx].clone();
                    return Some(command);
                }
            }
        }
        return None;
    }

    pub fn move_down(&mut self) -> Option<String> {
        if self.history.is_empty() {
            return None;
        }

        match self.arrow_idx {
            None => {
                return None;
            }
            Some(prev_idx) => {
                if prev_idx < self.history.len() - 1 {
                    let idx = prev_idx + 1;
                    let command = self.history[idx].clone();
                    self.arrow_idx = Some(idx);
                    return Some(command);
                } else {
                    self.arrow_idx = None;
                    return Some(String::from(""));
                }
            }
        }
    }

    pub fn find_match(&mut self, command: &str) -> Option<String> {
        if self.history.is_empty() {
            return None;
        }

        for item in self.history.iter().rev() {
            if !item.starts_with(command) {
                continue;
            }
            if item.len() <= command.len() {
                continue;
            }
            return  Some(item.clone());
        }

        return None;
    }

    pub fn reset_history_arrow(&mut self) {
        self.arrow_idx = None;
    }
}
