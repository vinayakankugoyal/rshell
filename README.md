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

## Repository Layout

This is a Cargo workspace with two crates:

- `src/` - **rshell**, the shell itself (the root package)
- `rscript/` - **rscript**, a small functional scripting language that rshell
  will embed. It also has its own REPL: `cargo run -p rscript`, or run a file
  with `cargo run -p rscript -- rscript/test.rsc`

## Building and Running

### With Nix

The included `shell.nix` provides the Rust toolchain (cargo, rustc, clippy,
rustfmt and rust-analyzer), so you don't need Rust installed:

```bash
nix-shell                     # enter the dev environment
cargo run                     # build and start rshell
```

Or run single commands without entering the shell:

```bash
nix-shell --run 'cargo build --release'
./target/release/rshell
```

### Without Nix

Install Rust 1.91 or newer (e.g. with [rustup](https://rustup.rs)), then:

```bash
cargo build --release
./target/release/rshell
```

## Testing

```bash
cargo test --workspace                    # or: nix-shell --run 'cargo test --workspace'
cargo clippy --workspace --all-targets    # lints
cargo fmt --all --check                   # formatting
```

## Installing as Your Shell

`install.sh` builds a release binary, copies it to `/usr/local/bin` and adds it
to `/etc/shells` (it uses `sudo`):

```bash
./install.sh                  # with Nix (not NixOS): nix-shell --run ./install.sh
chsh -s /usr/local/bin/rshell
```

On NixOS, `/etc/shells` is generated from your system configuration and is
read-only, so `install.sh` doesn't work there. Add rshell to your configuration
instead (`environment.shells`, `users.users.<name>.shell`).

## Usage Examples

```bash
$ ls -la
$ echo "Hello World" > output.txt
$ cat file.txt | grep pattern
$ history 10
$ cd ~/projects
```

## Requirements

- Rust 1.91 or higher, or Nix with nixpkgs 25.11 or newer (see `shell.nix`)
- Unix-like system (Linux, macOS)
- A [Nerd Font](https://www.nerdfonts.com) or Powerline-patched font for the prompt's arrow and git branch symbols

## License

MIT
