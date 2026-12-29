# thefuck-rs

[![CI](https://github.com/Aashish019/thefuck-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/Aashish019/thefuck-rs/actions/workflows/ci.yml)

A native Rust reimplementation of [thefuck](https://github.com/nvbn/thefuck)
(3.32) focused on startup/run speed. No Python runtime is involved.

![thefuck-rs demo](docs/demo.gif)

## Requirements

- Linux or WSL (uses `/dev/tty` and GNU `stty`)
- bash or zsh
- Rust stable toolchain (only needed to build from source)

## Install

### From source

```sh
git clone https://github.com/Aashish019/thefuck-rs.git
cd thefuck-rs
cargo build --release
install -Dm755 target/release/thefuck-rs ~/.local/bin/thefuck-rs
```

Then add the shell function to your `~/.bashrc` or `~/.zshrc`:

```sh
eval "$(~/.local/bin/thefuck-rs --alias)"
```

To use a different trigger name (default is `fuck`), pass it to `--alias`:

```sh
eval "$(~/.local/bin/thefuck-rs --alias oops)"
```

Prebuilt Linux x86_64 binaries are attached to tagged releases on the
[Releases](https://github.com/Aashish019/thefuck-rs/releases) page.

## Usage

After a failed command, run `fuck` to re-run it, capture its output, and get a
corrected command:

```text
$ gti status
bash: gti: command not found
$ fuck
git status
```

Useful options:

- `-y`, `--yes` — run the suggested command without confirmation
- `-d`, `--debug` — print debug information
- `-r`, `--repeat` — keep suggesting if the corrected command fails
- `--force-command <COMMAND>` — correct an explicit command instead of history
- `-v`, `--version` / `-h`, `--help`

## Configuration

Reads the same `~/.config/thefuck/settings.py` as upstream (a common subset of
settings) and the same `THEFUCK_*` environment variables. Example:

```python
# ~/.config/thefuck/settings.py
base_rules = [
    'sudo',
    'no_command',
    'apt_invalid_operation',
    'docker_not_command',
]
rules = base_rules
require_confirmation = True
wait_command = 3

# On WSL, speed up executable lookup by skipping mounted Windows paths
excluded_search_path_prefixes = ['/mnt']
```

The parser handles single- and multi-line literals (lists, dicts, strings,
numbers, booleans), `#` comments, simple `name = ...` variables, and top-level
`+` concatenation. Arbitrary Python expressions are not evaluated.

Supported settings include `rules`, `exclude_rules`, `priority`, `wait_command`,
`wait_slow_command`, `slow_commands`, `require_confirmation`, `no_colors`,
`debug`, `history_limit`, `alter_history`, `repeat`, `num_close_matches`,
`env`, and `excluded_search_path_prefixes`. `instant_mode` is accepted for
compatibility but currently a no-op.

## Status

Implemented:

- Drop-in `fuck` shell function for bash (`--alias [name]`); zsh uses the same
  generated function but is not covered by the CI test suite
- Reads the same `~/.config/thefuck/settings.py` (common subset of settings)
  and the same `THEFUCK_*` environment variables
- Same placeholder/`TF_HISTORY`/`TF_SHELL_ALIASES` wrapper protocol
- Re-runs the previous command to capture output, with `wait_command` /
  `wait_slow_command` timeouts
- Interactive selector (`enter`, arrows, `j`/`k`, `ctrl+c`) when
  `require_confirmation = True`
- Rule engine with priorities, `rules` / `exclude_rules`, and alias expansion

Rules ported so far (12 of 170 in upstream):

- `sudo`
- `no_command` (priority 3000)
- `cd_parent`
- `cd_mkdir`
- `mkdir_p`
- `python_command`
- `git_commit_add`
- `git_push`
- `apt_invalid_operation`
- `docker_not_command`
- `npm_wrong_command`
- `pip_unknown_command`

Adding a rule is one small `impl Rule` block in `src/rules.rs`; see
`all_rules()`.

## Benchmarks (WSL2)

| Implementation | Time for `fuck` (`cat /etc/shadow` → sudo suggestion) |
|---|---|
| Python thefuck, default settings | ~12 s (PATH stat scan of `/mnt/c`) |
| Python thefuck, `excluded_search_path_prefixes = ['/mnt']` | ~0.74 s |
| thefuck-rs (release) | ~0.017 s |

On WSL, excluding `/mnt` from PATH scanning is recommended for the Python
version as well.

## Tests

Unit tests:

```sh
cargo test
```

End-to-end integration tests (CLI, shell alias, history, config, timeouts,
interactive selector, and rules):

```sh
cargo build --release
./tests/integration.sh
```

CI runs `cargo fmt --check`, `cargo clippy -D warnings`, unit tests, and the
integration suite on every push and pull request.

## License

MIT — see [LICENSE.md](LICENSE.md). Based on
[thefuck](https://github.com/nvbn/thefuck) by Vladimir Iakovlev (MIT).
