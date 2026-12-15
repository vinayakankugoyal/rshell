//! How a REPL shows values: lists of records as tables, like
//!
//! ```text
//! name   kind  size
//! ─────  ────  ────
//! a.txt  file     6
//! src    dir   4096
//! ```
//!
//! and everything else the way it prints.

use crate::value::{Fields, Value};

/// Longer cells are cut short with `…`, so one long value can't push every
/// other column off the screen.
const MAX_CELL_WIDTH: usize = 40;

const COLUMN_GAP: &str = "  ";

/// `value` as a REPL should show it.
pub fn show(value: &Value) -> String {
    table(value).unwrap_or_else(|| value.to_string())
}

/// `value` as a table, if it's a non-empty list of records.
///
/// The columns are every field name, in the order they're first seen, so
/// records with different fields still line up; a missing field leaves an
/// empty cell. Columns holding only numbers are right-aligned.
pub fn table(value: &Value) -> Option<String> {
    let Value::List(items) = value else {
        return None;
    };
    let rows: Vec<&Fields> = items
        .iter()
        .map(|item| match item {
            Value::Record(fields) => Some(fields),
            _ => None,
        })
        .collect::<Option<_>>()?; // `None` if any item isn't a record.

    let mut columns: Vec<&str> = Vec::new();
    for row in &rows {
        for name in row.keys() {
            if !columns.contains(&name.as_str()) {
                columns.push(name);
            }
        }
    }
    if columns.is_empty() {
        return None; // No rows, or only empty records.
    }

    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            columns
                .iter()
                .map(|column| row.get(*column).map_or(String::new(), cell_text))
                .collect()
        })
        .collect();
    let numeric: Vec<bool> = columns
        .iter()
        .map(|column| {
            rows.iter()
                .filter_map(|row| row.get(*column))
                .all(|value| matches!(value, Value::Number(_)))
        })
        .collect();
    let widths: Vec<usize> = (0..columns.len())
        .map(|i| {
            cells
                .iter()
                .map(|row| width(&row[i]))
                .chain([width(columns[i])])
                .max()
                .unwrap_or(0)
        })
        .collect();

    let mut lines = Vec::with_capacity(rows.len() + 2);
    lines.push(format_row(&columns, &widths, &numeric));
    let rules: Vec<String> = widths.iter().map(|&w| "─".repeat(w)).collect();
    lines.push(format_row(&rules, &widths, &numeric));
    for row in &cells {
        lines.push(format_row(row, &widths, &numeric));
    }
    Some(lines.join("\n"))
}

/// One line of the table, each cell padded to its column's width.
fn format_row(cells: &[impl AsRef<str>], widths: &[usize], numeric: &[bool]) -> String {
    let padded: Vec<String> = cells
        .iter()
        .zip(widths)
        .zip(numeric)
        .map(|((cell, &width), &numeric)| {
            let cell = cell.as_ref();
            // `{:>width$}` pads by `char`s, which is what we measure in.
            match numeric {
                true => format!("{cell:>width$}"),
                false => format!("{cell:<width$}"),
            }
        })
        .collect();
    // The last column's padding would just be trailing spaces.
    padded.join(COLUMN_GAP).trim_end().to_string()
}

/// A value as one cell: strings without quotes, and on a single line.
fn cell_text(value: &Value) -> String {
    let text = match value {
        Value::Str(s) => s.replace('\n', "\\n").replace('\t', "\\t"),
        other => other.to_string(),
    };
    if width(&text) <= MAX_CELL_WIDTH {
        return text;
    }
    let mut cut: String = text.chars().take(MAX_CELL_WIDTH - 1).collect();
    cut.push('…');
    cut
}

/// Columns a cell takes up, counting characters rather than bytes. (Wide
/// characters like emoji take two columns; that's not accounted for.)
fn width(text: &str) -> usize {
    text.chars().count()
}
