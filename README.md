# thefuck-rs

A native Rust reimplementation of [thefuck](https://github.com/nvbn/thefuck)
(3.32) focused on startup/run speed. No Python runtime is involved.

## Status

Implemented:

- Drop-in `fuck` shell function for bash/zsh (`--alias [name]`)
- Reads the same `~/.config/thefuck/settings.py` (common subset of settings)
  and the same `THEFUCK_*` environment variables
- Same placeholder/`TF_HISTORY`/`TF_SHELL_ALIASES` wrapper protocol
- Re-runs the previous command to capture output, with `wait_command` /
  `wait_slow_command` timeouts
- Interactive selector (`enter`, arrows, `j`/`k`, `ctrl+c`) when
  `require_confirmation = True`
- Rule engine with priorities, `rules` / `exclude_rules`, and alias expansion

Rules ported so far (10 of 170 in upstream):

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

The rules currently enabled in `~/.config/thefuck/settings.py`
(`sudo`, `no_command`, `apt_invalid_operation`, `docker_not_command`) are fully covered. Adding a rule is one small
`impl Rule` block in `src/rules.rs`; see `all_rules()`.

## Build / install

```sh
cargo build --release
cp target/release/thefuck-rs ~/.local/bin/thefuck-rs
eval "$(~/.local/bin/thefuck-rs --alias)"   # or put this in ~/.bashrc
```

## Benchmarks (WSL2)

| Implementation | Time for `fuck` (`cat /etc/shadow` → sudo suggestion) |
|---|---|
| Python thefuck, default settings | ~12 s (PATH stat scan of `/mnt/c`) |
| Python thefuck, `excluded_search_path_prefixes = ['/mnt']` | ~0.74 s |
| thefuck-rs (release) | ~0.017 s |

On WSL, excluding `/mnt` from PATH scanning is recommended for the Python
version as well.

## Tests

```sh
cargo test
```

## License

MIT — see [LICENSE.md](LICENSE.md). Based on
[thefuck](https://github.com/nvbn/thefuck) by Vladimir Iakovlev (MIT).

