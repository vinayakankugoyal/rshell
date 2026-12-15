//! Interactive line editing: cursor movement, history browsing, gray
//! "autosuggestions" from history, and tab completion.

use std::io::{self, Write};

use crossterm::{
    cursor::MoveToColumn,
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    queue,
    style::{Print, PrintStyledContent, Stylize},
    terminal::{self, Clear, ClearType},
};

use crate::{completion, history::History, prompt::Prompt};

pub enum ReadResult {
    Line(String),
    /// Ctrl+C: discard this line (and any earlier lines of the same input).
    Interrupted,
    /// Ctrl+D on an empty line.
    Eof,
}

/// Reads one line from the user, with editing.
pub fn read_line(
    prompt: &Prompt,
    history: &mut History,
    context: &completion::Context,
) -> io::Result<ReadResult> {
    let _raw = RawMode::enable()?;
    history.stop_browsing();
    let mut editor = LineEditor {
        prompt,
        history,
        context,
        line: LineBuffer::default(),
        suggestion: None,
    };
    editor.redraw()?;

    loop {
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        if let Some(result) = editor.handle_key(key)? {
            return Ok(result);
        }
        editor.update_suggestion();
        editor.redraw()?;
    }
}

/// Raw mode (no line buffering, no echo, no Ctrl+C signal) for as long as this
/// value lives. `Drop` restores the terminal even on an early return or panic.
struct RawMode;

impl RawMode {
    fn enable() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        Ok(RawMode)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

struct LineEditor<'a> {
    prompt: &'a Prompt,
    history: &'a mut History,
    /// What kind of line this is, for tab completion.
    context: &'a completion::Context,
    line: LineBuffer,
    /// Gray text after the cursor: the rest of a matching history entry.
    suggestion: Option<String>,
}

impl LineEditor<'_> {
    fn handle_key(&mut self, key: KeyEvent) -> io::Result<Option<ReadResult>> {
        use KeyCode::*;
        const NONE: KeyModifiers = KeyModifiers::NONE;
        const SHIFT: KeyModifiers = KeyModifiers::SHIFT;
        const CTRL: KeyModifiers = KeyModifiers::CONTROL;
        const ALT: KeyModifiers = KeyModifiers::ALT;

        // Each arm returns `true` on success, or `false` to ring the bell.
        let ok = match (key.code, key.modifiers) {
            (Enter, _) => {
                self.suggestion = None;
                self.redraw()?; // Erase the gray suggestion before leaving the line.
                print!("\r\n");
                return Ok(Some(ReadResult::Line(self.line.text())));
            }
            (Char('d'), CTRL) if self.line.is_empty() => {
                print!("\r\n");
                return Ok(Some(ReadResult::Eof));
            }
            (Char('c'), CTRL) => {
                print!("^C\r\n");
                return Ok(Some(ReadResult::Interrupted));
            }
            (Char(c), NONE | SHIFT) => {
                self.line.insert(c);
                true
            }
            (Backspace, _) | (Char('h'), CTRL) => self.line.backspace(),
            (Delete, _) | (Char('d'), CTRL) => self.line.delete(),
            (Char('w'), CTRL) => self.line.delete_word_left(),
            (Left, NONE) | (Char('b'), CTRL) => self.line.left(),
            (Right, NONE) | (Char('f'), CTRL) => self.line.right() || self.accept_suggestion(),
            (Left, ALT | CTRL) | (Char('b'), ALT) => self.line.word_left(),
            (Right, ALT | CTRL) | (Char('f'), ALT) => self.line.word_right(),
            (Home, _) | (Char('a'), CTRL) => self.line.home(),
            (End, _) | (Char('e'), CTRL) => self.line.end() || self.accept_suggestion(),
            // Borrowing `self.history` and `self.line` at the same time is fine:
            // the borrow checker tracks struct fields separately.
            (Up, _) => match self.history.previous() {
                Some(entry) => {
                    self.line.set(entry);
                    true
                }
                None => false,
            },
            (Down, _) => match self.history.next() {
                Some(entry) => {
                    self.line.set(entry);
                    true
                }
                None => false,
            },
            (Tab, _) => self.complete()?,
            _ => true, // Ignore other keys silently.
        };
        if !ok {
            print!("\x07"); // Terminal bell.
        }
        Ok(None)
    }

    fn update_suggestion(&mut self) {
        self.suggestion = None;
        if self.line.at_end() {
            let text = self.line.text();
            if let Some(entry) = self.history.suggest(&text) {
                // `entry` starts with `text`, so this slice is on a char boundary.
                self.suggestion = Some(entry[text.len()..].to_string());
            }
        }
    }

    fn accept_suggestion(&mut self) -> bool {
        match self.suggestion.take() {
            Some(rest) => {
                self.line.insert_str(&rest);
                true
            }
            None => false,
        }
    }

    /// Returns `false` (ring the bell) if there was nothing to complete.
    fn complete(&mut self) -> io::Result<bool> {
        if !self.line.at_end() {
            return Ok(false);
        }
        let completion = completion::complete(&self.line.text(), self.context);
        let typed = completion.partial.len();

        match completion.candidates.as_slice() {
            [] => return Ok(false),
            [only] => {
                self.line.insert_str(&only[typed..]);
                if !only.ends_with('/')
                    && let Some(terminator) = completion.terminator
                {
                    self.line.insert(terminator);
                }
            }
            many => {
                let common = completion::longest_common_prefix(many);
                if common.len() > typed {
                    self.line.insert_str(&common[typed..]);
                } else {
                    self.suggestion = None;
                    self.redraw()?;
                    print_grid(many)?;
                }
            }
        }
        Ok(true)
    }

    /// Redraws the whole line. Every edit goes through here, so the screen
    /// can't get out of sync with `self.line`.
    fn redraw(&self) -> io::Result<()> {
        let mut out = io::stdout().lock();
        queue!(
            out,
            MoveToColumn(0),
            Print(self.prompt),
            Print(' '),
            Print(self.line.text()),
            Clear(ClearType::UntilNewLine),
        )?;
        if let Some(suggestion) = &self.suggestion {
            queue!(out, PrintStyledContent(suggestion.as_str().grey()))?;
        }
        let column = self.prompt.width + 1 + self.line.cursor;
        queue!(out, MoveToColumn(column as u16))?;
        out.flush()
    }
}

/// Prints `items` in columns below the current line.
fn print_grid(items: &[String]) -> io::Result<()> {
    let (term_width, _) = terminal::size().unwrap_or((80, 24));
    let col_width = items.iter().map(|s| s.chars().count()).max().unwrap_or(0) + 2;
    let columns = (term_width as usize / col_width).max(1);

    let mut out = io::stdout().lock();
    write!(out, "\r\n")?;
    for row in items.chunks(columns) {
        for item in row {
            write!(out, "{item:<col_width$}")?;
        }
        // Raw mode: "\n" alone moves down without returning to column 0.
        write!(out, "\r\n")?;
    }
    out.flush()
}

/// The text being edited and the cursor position, with no terminal I/O, so
/// it's easy to unit test.
///
/// Uses `Vec<char>` instead of `String` so the cursor is a *character* index.
/// With a `String`, indices are bytes, and inserting at a byte index in the
/// middle of a multi-byte character like `é` panics.
#[derive(Default)]
struct LineBuffer {
    chars: Vec<char>,
    /// Always in `0..=chars.len()`. `chars.len()` means "after the last char".
    cursor: usize,
}

/// The editing methods return `false` when they couldn't do anything
/// (e.g. Left at the start of the line), so the caller can ring the bell.
impl LineBuffer {
    fn text(&self) -> String {
        self.chars.iter().collect()
    }

    fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    fn at_end(&self) -> bool {
        self.cursor == self.chars.len()
    }

    fn set(&mut self, text: &str) {
        self.chars = text.chars().collect();
        self.cursor = self.chars.len();
    }

    fn insert(&mut self, c: char) {
        self.chars.insert(self.cursor, c);
        self.cursor += 1;
    }

    fn insert_str(&mut self, s: &str) {
        for c in s.chars() {
            self.insert(c);
        }
    }

    fn backspace(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        self.cursor -= 1;
        self.chars.remove(self.cursor);
        true
    }

    fn delete(&mut self) -> bool {
        if self.at_end() {
            return false;
        }
        self.chars.remove(self.cursor);
        true
    }

    fn left(&mut self) -> bool {
        self.move_to(self.cursor.saturating_sub(1))
    }

    fn right(&mut self) -> bool {
        self.move_to((self.cursor + 1).min(self.chars.len()))
    }

    fn home(&mut self) -> bool {
        self.move_to(0)
    }

    fn end(&mut self) -> bool {
        self.move_to(self.chars.len())
    }

    fn word_left(&mut self) -> bool {
        self.move_to(self.prev_word_start())
    }

    fn word_right(&mut self) -> bool {
        self.move_to(self.next_word_end())
    }

    fn delete_word_left(&mut self) -> bool {
        let start = self.prev_word_start();
        if start == self.cursor {
            return false;
        }
        self.chars.drain(start..self.cursor);
        self.cursor = start;
        true
    }

    fn move_to(&mut self, pos: usize) -> bool {
        let moved = pos != self.cursor;
        self.cursor = pos;
        moved
    }

    /// Skips whitespace left of the cursor, then the word before it.
    fn prev_word_start(&self) -> usize {
        let mut i = self.cursor;
        while i > 0 && self.chars[i - 1].is_whitespace() {
            i -= 1;
        }
        while i > 0 && !self.chars[i - 1].is_whitespace() {
            i -= 1;
        }
        i
    }

    /// Skips whitespace right of the cursor, then the word after it.
    fn next_word_end(&self) -> usize {
        let len = self.chars.len();
        let mut i = self.cursor;
        while i < len && self.chars[i].is_whitespace() {
            i += 1;
        }
        while i < len && !self.chars[i].is_whitespace() {
            i += 1;
        }
        i
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(text: &str, cursor: usize) -> LineBuffer {
        LineBuffer {
            chars: text.chars().collect(),
            cursor,
        }
    }

    #[test]
    fn insert_in_middle_with_multibyte_chars() {
        let mut b = buffer("café", 4);
        assert!(b.left());
        b.insert('x');
        assert_eq!(b.text(), "cafxé");
        assert_eq!(b.cursor, 4);
    }

    #[test]
    fn backspace_and_delete_at_edges() {
        let mut b = buffer("ab", 0);
        assert!(!b.backspace());
        assert!(b.delete());
        assert_eq!(b.text(), "b");
        b.end();
        assert!(!b.delete());
        assert!(b.backspace());
        assert!(b.is_empty());
    }

    #[test]
    fn ctrl_w_from_middle_of_line() {
        let mut b = buffer("echo hello world", 10); // cursor after "hello"
        assert!(b.delete_word_left());
        assert_eq!(b.text(), "echo  world");
        assert_eq!(b.cursor, 5);
    }

    #[test]
    fn ctrl_w_skips_trailing_spaces() {
        let mut b = buffer("ls -la   ", 9);
        b.delete_word_left();
        assert_eq!(b.text(), "ls ");
    }

    #[test]
    fn word_movement() {
        let mut b = buffer("git commit  -m", 14);
        b.word_left();
        assert_eq!(b.cursor, 12);
        b.word_left();
        assert_eq!(b.cursor, 4);
        b.word_right();
        assert_eq!(b.cursor, 10);
        b.word_right();
        assert_eq!(b.cursor, 14);
        assert!(!b.word_right());
    }

    #[test]
    fn set_moves_cursor_to_end() {
        let mut b = buffer("long text here", 2);
        b.set("ls");
        assert_eq!(b.cursor, 2);
        b.insert('!');
        assert_eq!(b.text(), "ls!");
    }
}
