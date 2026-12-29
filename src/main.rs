mod config;
mod exec;
mod rules;
mod shell;

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::process::{Command as Proc, Stdio};

use config::Settings;
use exec::{similarity, Context};
use rules::{get_corrected_commands, Command, Correction};

const PLACEHOLDER: &str = "THEFUCK_ARGUMENT_PLACEHOLDER";

struct TtyGuard {
    state: String,
}

impl Drop for TtyGuard {
    fn drop(&mut self) {
        let _ = Proc::new("stty")
            .args(["-F", "/dev/tty", &self.state])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn select_confirmed(corrections: &[Correction], no_colors: bool) -> Option<String> {
    let mut index = 0usize;
    let Ok(mut tty) = OpenOptions::new().read(true).write(true).open("/dev/tty") else {
        // No controlling terminal: behave like non-interactive confirmation.
        return Some(corrections[0].script.clone());
    };

    let state = Proc::new("stty")
        .args(["-F", "/dev/tty", "-g"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let _ = Proc::new("stty")
        .args([
            "-F", "/dev/tty", "-echo", "-icanon", "-isig", "min", "1", "time", "0",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _guard = if state.is_empty() {
        None
    } else {
        Some(TtyGuard { state })
    };

    let draw = |tty: &mut std::fs::File, idx: usize| {
        let script = &corrections[idx].script;
        if no_colors {
            let _ = write!(tty, "\r\x1b[K{} [enter/\u{2191}/\u{2193}/ctrl+c]", script);
        } else {
            let _ = write!(
                tty,
                "\r\x1b[K\x1b[1m{}\x1b[0m [enter/\u{2191}/\u{2193}/ctrl+c]",
                script
            );
        }
        let _ = tty.flush();
    };

    draw(&mut tty, index);
    let mut byte = [0u8; 1];
    loop {
        if tty.read_exact(&mut byte).is_err() {
            break;
        }
        match byte[0] {
            3 | b'q' => {
                let _ = write!(tty, "\r\nAborted\r\n");
                let _ = tty.flush();
                return None;
            }
            b'\r' | b'\n' => {
                let _ = write!(tty, "\r\n");
                let _ = tty.flush();
                return Some(corrections[index].script.clone());
            }
            b'k' | b'e' => {
                index = (index + corrections.len() - 1) % corrections.len();
                draw(&mut tty, index);
            }
            b'j' | b'n' => {
                index = (index + 1) % corrections.len();
                draw(&mut tty, index);
            }
            0x1b => {
                let mut seq = [0u8; 2];
                if tty.read_exact(&mut seq).is_ok() {
                    match seq {
                        [b'[', b'A'] | [b'O', b'A'] => {
                            index = (index + corrections.len() - 1) % corrections.len();
                            draw(&mut tty, index);
                        }
                        [b'[', b'B'] | [b'O', b'B'] => {
                            index = (index + 1) % corrections.len();
                            draw(&mut tty, index);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Some(corrections[index].script.clone())
}

fn find_raw_command(force: Option<String>, cli_command: &[String], ctx: &Context) -> String {
    if let Some(force) = force {
        return force;
    }
    if !ctx.history.is_empty() {
        for line in &ctx.history {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if line == ctx.alias
                || line.starts_with(&format!("{} ", ctx.alias))
                || line == "thefuck"
                || line == "fuck"
            {
                continue;
            }
            if similarity(&ctx.alias, line) < 0.5 {
                return line.to_string();
            }
        }
    }
    cli_command.join(" ")
}

struct Args {
    version: bool,
    help: bool,
    alias: Option<Option<String>>,
    yes: bool,
    debug: bool,
    repeat: bool,
    force_command: Option<String>,
    command: Vec<String>,
    /// True when invoked through the generated shell function, which captures
    /// stdout and `eval`s it. Human-readable output (help/version/alias) must
    /// go to stderr in that case so it is displayed instead of executed.
    via_alias_function: bool,
}

fn parse_args(raw: Vec<String>) -> Args {
    let mut args = Args {
        version: false,
        help: false,
        alias: None,
        yes: false,
        debug: false,
        repeat: false,
        force_command: None,
        command: Vec::new(),
        via_alias_function: false,
    };
    let mut items: Vec<String> = Vec::new();
    for arg in raw {
        if arg == PLACEHOLDER {
            args.via_alias_function = true;
            continue;
        }
        items.push(arg);
    }
    // If the first remaining item is not an option, it's a forced command.
    let mut i = 0usize;
    let mut after_separator = false;
    while i < items.len() {
        let item = &items[i];
        if after_separator {
            args.command.push(item.clone());
            i += 1;
            continue;
        }
        match item.as_str() {
            "--" => after_separator = true,
            "-v" | "--version" => args.version = true,
            "-h" | "--help" => args.help = true,
            "-y" | "--yes" | "--yeah" | "--hard" => args.yes = true,
            "-d" | "--debug" => args.debug = true,
            "-r" | "--repeat" => args.repeat = true,
            "-a" | "--alias" => {
                if i + 1 < items.len() && !items[i + 1].starts_with('-') {
                    args.alias = Some(Some(items[i + 1].clone()));
                    i += 1;
                } else {
                    args.alias = Some(None);
                }
            }
            "-l" | "--shell-logger" => {
                i += 1;
            }
            "--force-command" => {
                if i + 1 < items.len() {
                    args.force_command = Some(items[i + 1].clone());
                    i += 1;
                }
            }
            "--enable-experimental-instant-mode" => {}
            other if other.starts_with("--force-command=") => {
                args.force_command = Some(other["--force-command=".len()..].to_string());
            }
            other if other.starts_with('-') && other.len() > 1 => {
                // ignore unknown flags
            }
            _ => {
                args.command.push(item.clone());
            }
        }
        i += 1;
    }
    args
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let args = parse_args(raw);

    if args.version {
        let msg = format!(
            "The Fuck 3.32-rs using Rust {} and {}",
            env!("CARGO_PKG_VERSION"),
            shell::current_shell()
        );
        if args.via_alias_function {
            eprintln!("{msg}");
        } else {
            println!("{msg}");
        }
        return;
    }
    if args.help {
        let msg = "thefuck-rs - native Rust port of thefuck\n\n\
             USAGE:\n  thefuck-rs [--alias [NAME]]\n  thefuck-rs [OPTIONS] [COMMAND...]\n\n\
             OPTIONS:\n  -a, --alias [NAME]   print shell alias function\n  -v, --version        show version\n  \
             -y, --yes            run without confirmation\n  -d, --debug          print debug info\n  \
             -r, --repeat         repeat on failure\n  -h, --help           show help";
        if args.via_alias_function {
            eprintln!("{msg}");
        } else {
            println!("{msg}");
        }
        return;
    }
    if let Some(alias_opt) = args.alias {
        let mut settings = Settings::load();
        if args.debug {
            settings.debug = true;
        }
        let alias_name = alias_opt.unwrap_or_else(|| {
            std::env::var("TF_ALIAS")
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "fuck".to_string())
        });
        let exe = std::env::current_exe()
            .ok()
            .and_then(|p| p.to_str().map(|s| s.to_string()))
            .unwrap_or_else(|| "thefuck-rs".to_string());
        let alias_src = shell::alias_function(&exe, &alias_name, settings.alter_history);
        if args.via_alias_function {
            // Invoked as `fuck --alias ...` through the function: print it for
            // display instead of letting the shell `eval` it.
            eprint!("{alias_src}");
        } else {
            print!("{alias_src}");
        }
        return;
    }

    let mut settings = Settings::load();
    if args.yes {
        settings.require_confirmation = false;
    }
    if args.debug {
        settings.debug = true;
    }
    if args.repeat {
        settings.repeat = true;
    }

    let ctx = Context::new(settings);
    let raw_command = find_raw_command(args.force_command.clone(), &args.command, &ctx);
    let script = raw_command.trim().to_string();
    if script.is_empty() {
        eprintln!("No fucks given");
        std::process::exit(1);
    }
    let expanded = shell::expand_aliases(&script);
    ctx.debug(&format!("Script: {:?}; expanded: {:?}", script, expanded));
    let output = if expanded.trim().is_empty() {
        String::new()
    } else {
        exec::get_output(&script, &expanded, &ctx)
    };
    let cmd = Command::new(expanded.clone(), output);
    let corrections = get_corrected_commands(&cmd, &ctx);
    if corrections.is_empty() {
        if ctx.alias == "fuck" {
            eprintln!("No fucks given");
        } else {
            eprintln!("Nothing found");
        }
        std::process::exit(1);
    }

    let selected = if ctx.settings.require_confirmation && !args.yes {
        select_confirmed(&corrections, ctx.settings.no_colors)
    } else {
        if ctx.settings.no_colors {
            eprintln!("{}", corrections[0].script);
        } else {
            eprintln!("\x1b[1m{}\x1b[0m", corrections[0].script);
        }
        Some(corrections[0].script.clone())
    };

    if let Some(script) = selected {
        if ctx.settings.repeat {
            let mut quoted = script.replace('\'', "'\\''");
            let repeat = format!(
                "{} --repeat {}--force-command '{}'",
                ctx.alias,
                if ctx.settings.debug { "--debug " } else { "" },
                quoted
            );
            quoted = format!("{} || {}", script, repeat);
            println!("{}", quoted);
        } else {
            println!("{}", script);
        }
    } else {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_marks_alias_function_invocation() {
        let via_fn = parse_args(vec![PLACEHOLDER.to_string(), "--help".to_string()]);
        assert!(via_fn.via_alias_function);
        assert!(via_fn.help);

        let direct = parse_args(vec!["--help".to_string()]);
        assert!(!direct.via_alias_function);
        assert!(direct.help);

        let cmd = parse_args(vec![
            PLACEHOLDER.to_string(),
            "-y".to_string(),
            "git".to_string(),
            "status".to_string(),
        ]);
        assert!(cmd.via_alias_function);
        assert!(cmd.yes);
        assert_eq!(cmd.command, vec!["git", "status"]);
    }
}
