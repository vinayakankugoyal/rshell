use std::{env, fs::{File, OpenOptions}, io::{BufRead, BufReader, BufWriter, Write}};

pub struct History {
    file: Option<String>,
    history: Vec<String>,
    append_idx: usize,
    arrow_idx: Option<usize>,
}

impl History {
    pub fn new() -> Self {
        let mut history : Vec<String> = Vec::new();
        match env::var("HISTFILE") {
            Ok(hist_file) => {
                if let Ok(file )= File::open(&hist_file) {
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
                return Self {file: Some(hist_file), history: history, append_idx: history_length, arrow_idx: None }
            },
            Err(_) => {
                return  Self {file: None, history: history, append_idx: 0, arrow_idx: None }
            },
        }
    }

    pub fn push(&mut self, command: &str) {
        self.history.push(command.to_string());
    }

    pub fn show(&mut self) {
        for (i, h) in self.history.iter().enumerate() {
            print!("{} {}\r\n", i, h);
        }
    }

    pub fn show_n(&mut self, n: usize) {
        if n > self.history.len() {
            for (i, h) in self.history.iter().enumerate() {
                print!("{} {}\r\n", i, h);
            }
        } else {
            let start_idx = self.history.len() - n;
            for i in start_idx..self.history.len() {
                print!("{} {}\r\n", i, self.history[i]);
            }
        }
    }

    pub fn append(&mut self) {
        match &self.file {
            None => { return; },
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
        if let Ok(file )= OpenOptions::new().append(true).open(file_name) {  
            let mut writer = BufWriter::new(file);
            for h in &self.history[self.append_idx..] {
                writeln!(writer, "{}", h).unwrap();
            }
            writer.flush().unwrap();
            self.append_idx = self.history.len();
        }
    }

    pub fn read_file(&mut self, file_name: &str) {
        if let Ok(file )= File::open(file_name) {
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
            },
            Some(prev_idx) => {
                if prev_idx > 0 {
                    let idx = prev_idx - 1;
                    self.arrow_idx = Some(idx);
                    let command = self.history[idx].clone();
                    return  Some(command);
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
            None => {return None;},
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
            },
        }
    }

    pub fn reset_history_arrow(&mut self) {
        self.arrow_idx = None;
    }
}