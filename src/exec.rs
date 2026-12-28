use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command as Proc, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::Settings;
use crate::shell;

pub struct Context {
    pub settings: Settings,
    pub executables: Vec<String>,
    pub history: Vec<String>,
    pub alias: String,
}

impl Context {
    pub fn new(settings: Settings) -> Context {
        let alias = shell::get_alias_name();
        let history = get_history(&settings);
        let executables = get_all_executables(&settings);
        Context {
            settings,
            executables,
            history,
            alias,
        }
    }

    pub fn debug(&self, msg: &str) {
        if self.settings.debug {
            eprintln!("DEBUG: {}", msg);
        }
    }
}

pub fn get_history(settings: &Settings) -> Vec<String> {
    let raw = env::var("TF_HISTORY").unwrap_or_default();
    let mut lines: Vec<String> = raw
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    if let Some(limit) = settings.history_limit {
        if lines.len() > limit {
            lines = lines[lines.len() - limit..].to_vec();
        }
    }
    lines.reverse();
    lines
}

pub fn which(program: &str, settings: &Settings) -> Option<String> {
    if program.is_empty() {
        return None;
    }
    if program.contains('/') {
        let p = Path::new(program);
        return is_executable(p).then(|| program.to_string());
    }
    let path = env::var("PATH").ok()?;
    for dir in path.split(':') {
        if !settings.include_path(dir) {
            continue;
        }
        let candidate = Path::new(dir).join(program);
        if is_executable(&candidate) {
            return Some(candidate.to_string_lossy().to_string());
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    match fs::metadata(path) {
        Ok(meta) => meta.is_file() && (meta.permissions().mode() & 0o111 != 0),
        Err(_) => false,
    }
}

pub fn get_all_executables(settings: &Settings) -> Vec<String> {
    let mut names: HashSet<String> = HashSet::new();
    let path = env::var("PATH").unwrap_or_default();
    for dir in path.split(':') {
        if dir.is_empty() || !settings.include_path(dir) {
            continue;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "thefuck" || name == "fuck" || name == "thefuck-rs" {
                continue;
            }
            if let Ok(ft) = entry.file_type() {
                if ft.is_file() || ft.is_symlink() {
                    names.insert(name);
                }
            }
        }
    }
    for alias in shell::get_aliases().keys() {
        names.insert(alias.clone());
    }
    let mut result: Vec<String> = names.into_iter().collect();
    result.sort();
    result
}

pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let n = a.len();
    let m = b.len();
    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut cur = vec![0; m + 1];
    let mut prev2 = vec![0; m + 1];
    for i in 1..=n {
        cur[0] = i;
        for j in 1..=m {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            let mut v = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(prev2[j - 2] + 1);
            }
            cur[j] = v;
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[m]
}

pub fn similarity(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    let max_len = a.chars().count().max(b.chars().count());
    if max_len == 0 {
        return 1.0;
    }
    let dist = levenshtein(a, b);
    1.0 - (dist as f64 / max_len as f64)
}

pub fn get_close_matches<'a>(
    word: &str,
    possibilities: &'a [String],
    n: usize,
    cutoff: f64,
) -> Vec<&'a String> {
    let mut scored: Vec<(f64, &String)> = possibilities
        .iter()
        .filter(|p| !p.is_empty())
        .map(|p| (similarity(word, p), p))
        .filter(|(score, _)| *score >= cutoff)
        .collect();
    let word_len = word.chars().count();
    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                a.1.chars()
                    .count()
                    .abs_diff(word_len)
                    .cmp(&b.1.chars().count().abs_diff(word_len))
            })
            .then_with(|| a.1.cmp(b.1))
    });
    scored.into_iter().take(n).map(|(_, p)| p).collect()
}

pub fn get_closest<'a>(word: &str, possibilities: &'a [String]) -> Option<&'a String> {
    get_close_matches(word, possibilities, 1, 0.6)
        .into_iter()
        .next()
}

pub fn get_output(script: &str, expanded: &str, ctx: &Context) -> String {
    let started = Instant::now();
    let first = shell::split_command(expanded)
        .into_iter()
        .next()
        .unwrap_or_default();
    let is_slow = ctx.settings.slow_commands.contains(&first);
    let wait = if is_slow {
        ctx.settings.wait_slow_command
    } else {
        ctx.settings.wait_command
    };
    let shell_bin = if cfg!(target_os = "windows") {
        "sh"
    } else {
        "bash"
    };
    let mut cmd = Proc::new(shell_bin);
    cmd.arg("-c")
        .arg(expanded)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in &ctx.settings.env {
        cmd.env(k, v);
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(_) => return String::new(),
    };
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let out_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut s) = stdout.take() {
            let _ = s.read_to_end(&mut buf);
        }
        buf
    });
    let err_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut s) = stderr.take() {
            let _ = s.read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + Duration::from_secs(wait);
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => break,
        }
    }
    let out = out_thread.join().unwrap_or_default();
    let err = err_thread.join().unwrap_or_default();
    let mut combined = out;
    combined.extend_from_slice(&err);
    ctx.debug(&format!(
        "Ran {:?} (timeout {}s, timed_out={}) in {:?}",
        script,
        wait,
        timed_out,
        started.elapsed()
    ));
    String::from_utf8_lossy(&combined).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levenshtein_distances() {
        assert_eq!(levenshtein("", ""), 0);
        assert_eq!(levenshtein("abc", ""), 3);
        assert_eq!(levenshtein("", "abc"), 3);
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("teh", "the"), 1);
    }

    #[test]
    fn similarity_values() {
        assert_eq!(similarity("git", "git"), 1.0);
        assert!((similarity("git", "gut") - 2.0 / 3.0).abs() < 1e-12);
        assert_eq!(similarity("a", "ab"), 0.5);
    }

    #[test]
    fn close_matches_are_sorted_and_filtered() {
        let candidates: Vec<String> = ["git", "gti", "grep", "go"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let matches: Vec<&str> = get_close_matches("gti", &candidates, 2, 0.6)
            .into_iter()
            .map(|s| s.as_str())
            .collect();
        assert_eq!(matches.first().copied(), Some("gti"));
        assert!(matches.contains(&"git"));

        // Equal similarity scores prefer the candidate with closer length.
        let tie: Vec<String> = ["ppaa", "ps"].iter().map(|s| s.to_string()).collect();
        let ordered: Vec<&str> = get_close_matches("pa", &tie, 2, 0.5)
            .into_iter()
            .map(|s| s.as_str())
            .collect();
        assert_eq!(ordered.first().copied(), Some("ps"));
    }
}
