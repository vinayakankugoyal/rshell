# rshell

A custom shell implementation written in Rust with modern features.

## Features

- **Command Execution**: Run external commands and shell builtins
- **Command History**: Navigate through previous commands with up/down arrows; saved to `$HISTFILE` on exit
- **History Suggestions**: Matching commands from history appear in gray (press right arrow or End to accept)
- **Tab Completion**: Commands from your PATH and builtins, plus file and directory paths
- **Line Editing**: Move and edit anywhere in the command line (see key bindings below)
- **I/O Redirection**: `>`, `>>`, `1>`, `1>>`, `2>`, `2>>`, per command in a pipeline
- **Piping**: Chain multiple commands together with `|`, including builtins
- **Quoting**: `'single'`, `"double"` and `\` escapes; `~` expands to `$HOME`
- **Job Control**: Ctrl+Z suspends the running pipeline, `jobs` lists them, `fg` resumes one
- **Startup File**: `~/.rshellrc` is run on startup (blank lines and `#` comments are skipped)

## Key Bindings

| Keys | Action |
| --- | --- |
| Left / Right, Ctrl+B / Ctrl+F | Move one character |
| Alt+Left / Alt+Right, Alt+B / Alt+F | Move one word |
| Home / End, Ctrl+A / Ctrl+E | Start / end of line |
| Backspace, Delete | Delete before / under the cursor |
| Ctrl+W | Delete the word before the cursor |
| Up / Down | Browse history |
| Tab | Complete command or path |
| Ctrl+C | Discard the current line |
| Ctrl+D | Exit (on an empty line) |

## Builtin Commands

- `exit [CODE]` - Exit the shell
- `echo` - Print text to stdout
- `type` - Display command type and location
- `pwd` - Print current working directory
- `cd [DIR]` - Change directory (`$HOME` if no argument)
- `history` - View and manage command history
  - `history` - Show all history
  - `history N` - Show last N commands
  - `history -r FILE` - Read history from file
  - `history -w FILE` - Write history to file
  - `history -a FILE` - Append new history entries to file
- `path` - Show `$PATH`, one directory per line
  - `path -a DIR...` - Append directories to `$PATH`
  - `path -p DIR...` - Prepend directories to `$PATH`
  - `path -r DIR...` - Remove directories from `$PATH`
- `source FILE` - Run each line of FILE as a command
- `jobs` - List stopped jobs
- `fg [JOB]` - Resume a stopped job (the most recent one by default)

## Building

```bash
cargo build --release
```

## Testing

```bash
cargo test
```
## Running

```bash
cargo run
# or after building
./target/release/rshell
```

## Usage Examples

```bash
$ ls -la
$ echo "Hello World" > output.txt
$ cat file.txt | grep pattern
$ history 10
$ cd ~/projects
```

## Requirements

- Rust 1.91 or higher
- Unix-like system (Linux, macOS)

## License

MIT
