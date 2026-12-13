use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, BufRead, BufReader, BufWriter, Write},
};

pub struct History {
    /// File from `$HISTFILE`, saved to on exit.
    file: Option<String>,
    entries: Vec<String>,
    /// Entries before this index have already been written to a file.
    saved_up_to: usize,
    /// Position while browsing with the arrow keys; `None` = not browsing.
    cursor: Option<usize>,
}

impl History {
    pub fn new() -> Self {
        let file = env::var("HISTFILE").ok();
        // A missing history file is normal (first run), so ignore errors here.
        let entries = file
            .as_deref()
            .and_then(|f| read_lines(f).ok())
            .unwrap_or_default();
        Self {
            file,
            saved_up_to: entries.len(),
            entries,
            cursor: None,
        }
    }

    pub fn push(&mut self, command: &str) {
        let command = command.trim();
        if !command.is_empty() {
            self.entries.push(command.to_string());
        }
    }

    /// Writes the last `n` entries (or all of them), numbered like bash does.
    pub fn show(&self, n: Option<usize>, out: &mut dyn Write) -> io::Result<()> {
        let start = n.map_or(0, |n| self.entries.len().saturating_sub(n));
        for (i, entry) in self.entries.iter().enumerate().skip(start) {
            writeln!(out, "{:>5}  {}", i + 1, entry)?;
        }
        Ok(())
    }

    /// Appends new entries to `$HISTFILE`, if set.
    pub fn save(&mut self) -> io::Result<()> {
        match self.file.clone() {
            Some(file) => self.append_to(&file),
            None => Ok(()),
        }
    }

    /// Appends entries not yet written to any file (`history -a`).
    pub fn append_to(&mut self, path: &str) -> io::Result<()> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        write_lines(file, &self.entries[self.saved_up_to..])?;
        self.saved_up_to = self.entries.len();
        Ok(())
    }

    /// Overwrites `path` with the whole history (`history -w`).
    pub fn write_to(&self, path: &str) -> io::Result<()> {
        write_lines(File::create(path)?, &self.entries)
    }

    /// Adds every line of `path` to the history (`history -r`).
    pub fn read_from(&mut self, path: &str) -> io::Result<()> {
        self.entries.extend(read_lines(path)?);
        Ok(())
    }

    /// Up arrow: returns the previous entry, or `None` at the oldest one.
    pub fn previous(&mut self) -> Option<&str> {
        let idx = match self.cursor {
            None => self.entries.len().checked_sub(1)?,
            Some(i) => i.checked_sub(1)?,
        };
        self.cursor = Some(idx);
        Some(&self.entries[idx])
    }

    /// Down arrow: returns the next entry, an empty line after the newest one,
    /// or `None` when not browsing.
    pub fn next(&mut self) -> Option<&str> {
        let idx = self.cursor? + 1;
        if idx < self.entries.len() {
            self.cursor = Some(idx);
            Some(&self.entries[idx])
        } else {
            self.cursor = None;
            Some("")
        }
    }

    pub fn stop_browsing(&mut self) {
        self.cursor = None;
    }

    /// The most recent entry that starts with `prefix` (for the gray suggestion).
    pub fn suggest(&self, prefix: &str) -> Option<&str> {
        if prefix.is_empty() {
            return None;
        }
        self.entries
            .iter()
            .rev()
            .find(|e| e.len() > prefix.len() && e.starts_with(prefix))
            .map(String::as_str)
    }
}

fn read_lines(path: &str) -> io::Result<Vec<String>> {
    let reader = BufReader::new(File::open(path)?);
    let mut lines = Vec::new();
    for line in reader.lines() {
        let line = line?;
        if !line.trim().is_empty() {
            lines.push(line);
        }
    }
    Ok(lines)
}

fn write_lines(file: File, lines: &[String]) -> io::Result<()> {
    let mut writer = BufWriter::new(file);
    for line in lines {
        writeln!(writer, "{line}")?;
    }
    writer.flush()
}
