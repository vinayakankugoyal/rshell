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
    /// If set, browsing and suggestions only see entries starting with this,
    /// and show them without it. See [`History::set_view`].
    view: Option<String>,
}

/// `entry` as seen through `view`, or `None` if it's hidden.
fn visible<'a>(view: &Option<String>, entry: &'a str) -> Option<&'a str> {
    match view {
        Some(prefix) => entry.strip_prefix(prefix.as_str()),
        None => Some(entry),
    }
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
            view: None,
        }
    }

    /// Limits browsing and suggestions to entries starting with `prefix`,
    /// shown without it. Command mode uses this to hide rscript lines (which
    /// would fail as commands) and the `!! ` its own lines are saved with.
    pub fn set_view(&mut self, prefix: Option<String>) {
        self.view = prefix;
        self.cursor = None;
    }

    /// The index of the closest visible entry in `indices`.
    fn find_visible(&self, mut indices: impl Iterator<Item = usize>) -> Option<usize> {
        indices.find(|&i| visible(&self.view, &self.entries[i]).is_some())
    }

    fn visible_at(&self, idx: usize) -> Option<&str> {
        visible(&self.view, &self.entries[idx])
    }

    pub fn push(&mut self, command: &str) {
        let command = command.trim();
        if !command.is_empty() {
            self.entries.push(command.to_string());
        }
    }

    pub fn entries(&self) -> &[String] {
        &self.entries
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
        let end = self.cursor.unwrap_or(self.entries.len());
        let idx = self.find_visible((0..end).rev())?;
        self.cursor = Some(idx);
        self.visible_at(idx)
    }

    /// Down arrow: returns the next entry, an empty line after the newest one,
    /// or `None` when not browsing.
    pub fn next(&mut self) -> Option<&str> {
        let start = self.cursor? + 1;
        match self.find_visible(start..self.entries.len()) {
            Some(idx) => {
                self.cursor = Some(idx);
                self.visible_at(idx)
            }
            None => {
                self.cursor = None;
                Some("")
            }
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
            .filter_map(|e| visible(&self.view, e))
            .find(|e| e.len() > prefix.len() && e.starts_with(prefix))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn history(entries: &[&str]) -> History {
        History {
            file: None,
            saved_up_to: entries.len(),
            entries: entries.iter().map(|e| e.to_string()).collect(),
            cursor: None,
            view: None,
        }
    }

    #[test]
    fn browses_everything_without_a_view() {
        let mut h = history(&["!! ls", "fib(3)", "!! git status"]);
        assert_eq!(h.previous(), Some("!! git status"));
        assert_eq!(h.previous(), Some("fib(3)"));
        assert_eq!(h.previous(), Some("!! ls"));
        assert_eq!(h.previous(), None);
        assert_eq!(h.next(), Some("fib(3)"));
    }

    #[test]
    fn view_hides_other_entries_and_strips_the_prefix() {
        let mut h = history(&["!! ls", "fib(3)", "!! git status", "let x = 1"]);
        h.set_view(Some("!! ".to_string()));
        assert_eq!(h.previous(), Some("git status"));
        assert_eq!(h.previous(), Some("ls"));
        assert_eq!(h.previous(), None);
        assert_eq!(h.next(), Some("git status"));
        assert_eq!(h.next(), Some(""));
    }

    #[test]
    fn suggestions_respect_the_view() {
        let mut h = history(&["!! git status", "git_info()"]);
        assert_eq!(h.suggest("git"), Some("git_info()"));
        h.set_view(Some("!! ".to_string()));
        assert_eq!(h.suggest("git"), Some("git status"));
    }
}
