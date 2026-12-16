# rshell

A custom shell implementation written in Rust with modern features.

## Two Modes

rshell runs [rscript](rscript/), a small functional language, by default. Shell
commands are one `!!` away:

```
 λ  ~/projects/rshell  let dir = "src"
 λ  ~/projects/rshell  let fib = fn(n) -> if n <= 1 then n else fib(n - 1) + fib(n - 2)
 λ  ~/projects/rshell  fib(20)
6765
 λ  ~/projects/rshell  !! ls -la $dir        # one command
 λ  ~/projects/rshell  !!                    # switch to command mode
 $  ~/projects/rshell  git status
 $  ~/projects/rshell  wc -l $dir/*.rs        # $variables still work
 $  ~/projects/rshell  !!                    # back to rscript
```

- `!! cmd` runs `cmd` as a shell command, in either mode
- `!!` on its own switches between script mode (`λ`) and command mode (`$`)
- In commands, `$name` and `$(expression)` insert rscript values. A list on
  its own becomes one argument per item, with no word-splitting surprises:
  `let files = ["a.txt", "my notes.txt"]` then `!! wc -l $files`.
  Names that aren't rscript variables fall back to environment variables
  (`$HOME`).
- `!-` starts a block of commands, one per line, ending with `-!` on its own
  line. They run in order and the block stops at the first one that fails:

  ```
   λ  ~/projects/rshell  !-
    ...  git fetch
    ...  git rebase origin/main
    ...  cargo test
    ...  -!
  ```
- rscript can span lines too: input that stops partway, like `[1,` or
  `let sq = fn(n) ->`, continues on the next line. Ctrl+C throws away the
  whole unfinished input.
- `~/.rshellrc` works the same way, so it can define multi-line functions,
  run blocks, and use `!!`.
- Command-mode lines are saved to history as `!! cmd`, so they run the same
  way when recalled from either mode. In command mode, history and
  suggestions only show command lines.

## rscript in a Nutshell

```
let n = 42                                   # numbers, strings, booleans, nil
let names = ["ada", "grace"]                 # lists: names[0], names[-1]
let user = {name: "ada", langs: 2}           # records: user.name
let greet = fn(who) -> "hi " + who           # functions are values
let fact = fn(n) -> if n <= 1 then 1 else n * fact(n - 1)
let area = fn(w, h) -> {                     # blocks: local lets, last value wins
  let sq = w * h;
  sq / 2
}
range(10) |> filter(fn(n) -> n % 2) |> map(fn(n) -> n * n)   # x |> f(a) is f(x, a)
["a", "b"] |> each(println)                  # each is map for side effects: returns nil
user ++ {langs: 3}                           # ++ joins lists and strings, merges records
"tab\there, quote \" and newline\n"          # escapes
```

Separate statements with `;`. `help()` lists every function with how to call
it and what it does. rscript also runs on its own: `cargo run -p rscript`.

Records keep their fields in the order written. At the prompt, a list of
records is shown as a table, with columns in that order:

```
 λ  ~/projects/rshell  files("src") |> filter(fn(f) -> f.size > 8000)
name           kind   size  ext  hidden  path
─────────────  ────  ─────  ───  ──────  ─────────────────
builtins.rs    file   8884  rs   false   src/builtins.rs
completion.rs  file   8916  rs   false   src/completion.rs
editor.rs      file  12673  rs   false   src/editor.rs
parser.rs      file  14566  rs   false   src/parser.rs
shell.rs       file  27447  rs   false   src/shell.rs
```

## Scripts and `-c`

```bash
rshell greet.rsh ann bo         # run an rscript file; `args` is ["ann", "bo"]
rshell < greet.rsh              # the same, read from stdin
rshell -c 'git status'          # run command lines, like sh -c
```

Files run as rscript, just as if typed at the prompt, so `!!` lines and `!-`
blocks work in them too. A `#!/usr/bin/env rshell` first line makes a file
executable on its own:

```
#!/usr/bin/env rshell
let greet = fn(name) ->
  "hello, " ++ name

map(args, greet)
!! echo done
```

`-c` is different: it runs **command lines**, because that's what other
programs send to your `$SHELL` (`ssh host ls`, scp, rsync, git over ssh,
editors running a command). Start the text with a `!!` line to switch it to
rscript. As with `sh -c`, the argument after the commands is a name for the
script, and the rest are its `args`.

rshell exits with the status of the last thing it ran (or the one given to
`exit`). A command's status is its own. rscript's status is 0, or 1 if it
failed. Scripts don't read `~/.rshellrc`, save history, or do job control.

## Features

- **Command Execution**: Run external commands and shell builtins
- **Command History**: Navigate through previous commands with up/down arrows; saved to `$HISTFILE` on exit
- **History Suggestions**: Matching commands from history appear in gray (press right arrow or End to accept)
- **Tab Completion**: Commands from your PATH and builtins, file and directory paths, and rscript names
- **Line Editing**: Move and edit anywhere in the command line (see key bindings below)
- **I/O Redirection**: `>`, `>>`, `1>`, `1>>`, `2>`, `2>>`, per command in a pipeline
- **Piping**: Chain multiple commands together with `|`, including builtins
- **Quoting**: `'single'`, `"double"` and `\` escapes; `~` expands to `$HOME`
- **Job Control**: Ctrl+Z suspends the running pipeline, `jobs` lists them, `fg` resumes one
- **Startup File**: `~/.rshellrc` is run on startup, as if typed at the prompt (blank lines and `#` comments are skipped)

## Key Bindings

| Keys | Action |
| --- | --- |
| Left / Right, Ctrl+B / Ctrl+F | Move one character |
| Alt+Left / Alt+Right, Alt+B / Alt+F | Move one word |
| Home / End, Ctrl+A / Ctrl+E | Start / end of line |
| Backspace, Delete | Delete before / under the cursor |
| Ctrl+W | Delete the word before the cursor |
| Up / Down | Browse history |
| Tab | Complete: commands and paths in command lines; rscript names, or paths inside strings, in script mode |
| Ctrl+C | Discard the current line |
| Ctrl+D | Exit (on an empty line) |

## Environment Variables

In script mode, `env` is a record of the environment variables. Variables
whose names end in `PATH` are lists. Change one by rebinding `env`, and
programs you run see the change:

```
# ~/.rshellrc
let env = env ++ {
  EDITOR: "vim",
  PATH: ["~/bin", "~/.cargo/bin"] ++ env.PATH    # a leading ~ is expanded
}
```

`env` is reloaded from the real environment before each line, so changes made
in command mode (like `path -a DIR`) show up too.

## Functions

In script mode, the shell's features are rscript functions that return
values instead of printing text. `help()` lists them all, along with
rscript's own functions, as a table you can filter like any other list;
`help("map")` (or `help(map)`) shows just one.

- `cd()`, `cd(dir)` - Change directory; returns the new one
- `cwd()` - The current directory
- `exit()`, `exit(code)` - Exit the shell
- `files()`, `files(dir)` - Directory entries, as `{name, kind, size, ext, hidden, path}`
  records; `kind` is `"file"`, `"dir"`, `"link"` or `"other"`
- `sh(command_line)` - Run a command line and collect its output, as
  `{ok, status, out, err}`. Ctrl+C still stops it.
- `history()`, `history(count)` - Previous lines, as a list of strings
- `jobs()` - Stopped jobs, as a list of `{id, command}` records
- `fg()`, `fg(job_id)` - Resume a stopped job (the most recent one by default)
- `source(file)` - Run each line of a file as if typed at the prompt
- `which(program)` - Where `program` is on `$PATH`, or `nil`

So you can write things like:

```
map(filter(files("src"), fn(f) -> f.size > 8000), fn(f) -> f.name)
lines(sh("git branch --format=%(refname:short)").out)
if sh("git diff --quiet").ok then "clean" else "dirty"
```

## Builtin Commands

These are for command mode (or after `!!`):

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
- `source FILE` - Run each line of FILE as if typed at the prompt (a `!!` in the file doesn't change your mode)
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

`rscript/tests/properties.rs` holds property tests: they generate random
programs and check what must hold for every one (showing code and parsing it
back gives the same code, joining lines keeps the meaning, nothing panics).
They run 256 programs each by default; for a deeper search:

```bash
PROPTEST_CASES=100000 cargo test --release -p rscript --test properties
```

A failure is shrunk to the smallest program that still fails, and saved under
`rscript/tests/` so it's tried first on every later run. Commit those files.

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
