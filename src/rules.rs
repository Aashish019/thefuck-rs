use crate::exec::{get_close_matches, get_closest, which, Context};
use crate::shell;

const DEFAULT_PRIORITY: i32 = 1000;

pub struct Command {
    pub script: String,
    pub output: String,
    pub parts: Vec<String>,
}

impl Command {
    pub fn new(script: String, output: String) -> Command {
        let parts = shell::split_command(&script);
        Command {
            script,
            output,
            parts,
        }
    }

    pub fn output_lower(&self) -> String {
        self.output.to_lowercase()
    }

    pub fn first(&self) -> &str {
        self.parts.first().map(|s| s.as_str()).unwrap_or("")
    }
}

pub struct Correction {
    pub script: String,
    #[allow(dead_code)]
    pub priority: i32,
    #[allow(dead_code)]
    pub rule: &'static str,
}

pub trait Rule: Sync {
    fn name(&self) -> &'static str;
    fn priority(&self) -> i32 {
        DEFAULT_PRIORITY
    }
    fn requires_output(&self) -> bool {
        true
    }
    fn matches(&self, cmd: &Command, ctx: &Context) -> bool;
    fn corrections(&self, cmd: &Command, ctx: &Context) -> Vec<String>;
}

pub fn all_rules() -> Vec<Box<dyn Rule>> {
    vec![
        Box::new(Sudo),
        Box::new(CdParent),
        Box::new(CdMkdir),
        Box::new(MkdirP),
        Box::new(PythonCommand),
        Box::new(GitCommitAdd),
        Box::new(GitPush),
        Box::new(AptInvalidOperation),
        Box::new(DockerNotCommand),
        Box::new(NpmWrongCommand),
        Box::new(PipUnknownCommand),
        Box::new(NoCommand),
    ]
}

pub fn enabled_rules(ctx: &Context) -> Vec<Box<dyn Rule>> {
    let mut rules: Vec<Box<dyn Rule>> = all_rules()
        .into_iter()
        .filter(|rule| {
            let name = rule.name();
            if ctx.settings.exclude_rules.iter().any(|r| r == name) {
                return false;
            }
            match &ctx.settings.rules {
                None => true,
                Some(list) => list.iter().any(|r| r == "ALL_ENABLED" || r == name),
            }
        })
        .collect();
    rules.sort_by_key(|rule| {
        ctx.settings
            .priority
            .get(rule.name())
            .copied()
            .unwrap_or_else(|| rule.priority())
    });
    rules
}

pub fn get_corrected_commands(cmd: &Command, ctx: &Context) -> Vec<Correction> {
    let rules = enabled_rules(ctx);
    let mut out = Vec::new();
    let mut order = 0usize;
    for rule in rules {
        if rule.requires_output() && cmd.output.is_empty() {
            continue;
        }
        if rule.matches(cmd, ctx) {
            let prio = ctx
                .settings
                .priority
                .get(rule.name())
                .copied()
                .unwrap_or_else(|| rule.priority());
            for script in rule.corrections(cmd, ctx) {
                if !script.is_empty() && script != cmd.script {
                    out.push((prio, order, rule.name(), script));
                    order += 1;
                }
            }
        }
    }
    out.sort_by_key(|(prio, order, _, _)| (*prio, *order));
    let mut seen = std::collections::HashSet::new();
    out.into_iter()
        .filter(|(_, _, _, script)| seen.insert(script.clone()))
        .map(|(priority, _, rule, script)| Correction {
            script,
            priority,
            rule,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// helpers

fn replace_argument(script: &str, from: &str, to: &str) -> String {
    let suffix = format!(" {}", from);
    if script.ends_with(&suffix) {
        let cut = script.len() - suffix.len();
        return format!("{} {}", &script[..cut], to);
    }
    let needle = format!(" {} ", from);
    if let Some(pos) = script.find(&needle) {
        return format!(
            "{} {} {}",
            &script[..pos],
            to,
            &script[pos + needle.len()..]
        );
    }
    script.to_string()
}

fn without_sudo(cmd: &Command) -> (Command, bool) {
    if let Some(rest) = cmd.script.strip_prefix("sudo ") {
        let c = Command::new(rest.to_string(), cmd.output.clone());
        (c, true)
    } else {
        (Command::new(cmd.script.clone(), cmd.output.clone()), false)
    }
}

fn with_sudo(scripts: Vec<String>, had_sudo: bool) -> Vec<String> {
    if had_sudo {
        scripts.into_iter().map(|s| format!("sudo {}", s)).collect()
    } else {
        scripts
    }
}

// ---------------------------------------------------------------------------
// sudo rule

struct Sudo;

const SUDO_PATTERNS: &[&str] = &[
    "permission denied",
    "eacces",
    "pkg: insufficient privileges",
    "you cannot perform this operation unless you are root",
    "non-root users cannot",
    "operation not permitted",
    "not super-user",
    "superuser privilege",
    "root privilege",
    "this command has to be run under the root user.",
    "this operation requires root.",
    "requested operation requires superuser privilege",
    "must be run as root",
    "must run as root",
    "must be superuser",
    "must be root",
    "need to be root",
    "need root",
    "needs to be run as root",
    "only root can ",
    "you don't have access to the history db.",
    "authentication is required",
    "edspermissionerror",
    "you don't have write permissions",
    "use `sudo`",
    "sudorequirederror",
    "error: insufficient privileges",
    "updatedb: can not open a temporary file",
];

impl Rule for Sudo {
    fn name(&self) -> &'static str {
        "sudo"
    }

    fn matches(&self, cmd: &Command, _ctx: &Context) -> bool {
        if !cmd.parts.is_empty() && !cmd.parts.iter().any(|p| p == "&&") && cmd.parts[0] == "sudo" {
            return false;
        }
        let output = cmd.output_lower();
        SUDO_PATTERNS.iter().any(|p| output.contains(p))
    }

    fn corrections(&self, cmd: &Command, _ctx: &Context) -> Vec<String> {
        if cmd.script.contains("&&") {
            let joined = cmd
                .parts
                .iter()
                .filter(|p| p.as_str() != "sudo")
                .cloned()
                .collect::<Vec<_>>()
                .join(" ");
            vec![format!("sudo sh -c \"{}\"", joined)]
        } else if cmd.script.contains('>') {
            let escaped = cmd.script.replace('"', "\\\"");
            vec![format!("sudo sh -c \"{}\"", escaped)]
        } else {
            vec![format!("sudo {}", cmd.script)]
        }
    }
}

// ---------------------------------------------------------------------------
// cd_parent

struct CdParent;

impl Rule for CdParent {
    fn name(&self) -> &'static str {
        "cd_parent"
    }

    fn requires_output(&self) -> bool {
        false
    }

    fn matches(&self, cmd: &Command, _ctx: &Context) -> bool {
        cmd.script.trim() == "cd.."
    }

    fn corrections(&self, _cmd: &Command, _ctx: &Context) -> Vec<String> {
        vec!["cd ..".to_string()]
    }
}

// ---------------------------------------------------------------------------
// cd_mkdir

struct CdMkdir;

impl Rule for CdMkdir {
    fn name(&self) -> &'static str {
        "cd_mkdir"
    }

    fn matches(&self, cmd: &Command, _ctx: &Context) -> bool {
        let (c, _) = without_sudo(cmd);
        if !c.script.starts_with("cd ") {
            return false;
        }
        let out = c.output_lower();
        out.contains("no such file or directory")
            || out.contains("cd: can't cd to")
            || out.contains("does not exist")
    }

    fn corrections(&self, cmd: &Command, _ctx: &Context) -> Vec<String> {
        let (c, had_sudo) = without_sudo(cmd);
        if let Some(rest) = c.script.strip_prefix("cd ") {
            let rest = rest.trim();
            with_sudo(vec![format!("mkdir -p {} && cd {}", rest, rest)], had_sudo)
        } else {
            Vec::new()
        }
    }
}

// ---------------------------------------------------------------------------
// mkdir_p

struct MkdirP;

impl Rule for MkdirP {
    fn name(&self) -> &'static str {
        "mkdir_p"
    }

    fn matches(&self, cmd: &Command, _ctx: &Context) -> bool {
        let (c, _) = without_sudo(cmd);
        c.script.contains("mkdir") && c.output.contains("No such file or directory")
    }

    fn corrections(&self, cmd: &Command, _ctx: &Context) -> Vec<String> {
        let (c, had_sudo) = without_sudo(cmd);
        if let Some(pos) = c.script.find("mkdir ") {
            let mut replaced = String::new();
            replaced.push_str(&c.script[..pos]);
            replaced.push_str("mkdir -p ");
            replaced.push_str(&c.script[pos + "mkdir ".len()..]);
            with_sudo(vec![replaced], had_sudo)
        } else {
            Vec::new()
        }
    }
}

// ---------------------------------------------------------------------------
// python_command

struct PythonCommand;

impl Rule for PythonCommand {
    fn name(&self) -> &'static str {
        "python_command"
    }

    fn matches(&self, cmd: &Command, _ctx: &Context) -> bool {
        let (c, _) = without_sudo(cmd);
        c.first().ends_with(".py")
            && (c.output.contains("Permission denied") || c.output.contains("command not found"))
    }

    fn corrections(&self, cmd: &Command, _ctx: &Context) -> Vec<String> {
        let (c, had_sudo) = without_sudo(cmd);
        with_sudo(vec![format!("python {}", c.script)], had_sudo)
    }
}

// ---------------------------------------------------------------------------
// git_commit_add

struct GitCommitAdd;

impl Rule for GitCommitAdd {
    fn name(&self) -> &'static str {
        "git_commit_add"
    }

    fn matches(&self, cmd: &Command, _ctx: &Context) -> bool {
        let first = cmd.first();
        (first == "git" || first == "hub")
            && cmd.parts.iter().any(|p| p == "commit")
            && cmd.output.contains("no changes added to commit")
    }

    fn corrections(&self, cmd: &Command, _ctx: &Context) -> Vec<String> {
        vec![
            replace_argument(&cmd.script, "commit", "commit -a"),
            replace_argument(&cmd.script, "commit", "commit -p"),
        ]
    }
}

// ---------------------------------------------------------------------------
// git_push

struct GitPush;

impl Rule for GitPush {
    fn name(&self) -> &'static str {
        "git_push"
    }

    fn matches(&self, cmd: &Command, _ctx: &Context) -> bool {
        let first = cmd.first();
        (first == "git" || first == "hub")
            && cmd.parts.iter().any(|p| p == "push")
            && cmd.output.contains("git push --set-upstream")
    }

    fn corrections(&self, cmd: &Command, _ctx: &Context) -> Vec<String> {
        let Some(pos) = cmd.output.rfind("git push ") else {
            return Vec::new();
        };
        let rest = &cmd.output[pos + "git push ".len()..];
        let arguments = rest
            .split('\n')
            .next()
            .unwrap_or("")
            .trim()
            .replace('\'', "\\'");
        if arguments.is_empty() {
            return Vec::new();
        }
        let mut parts = cmd.parts.clone();
        if let Some(idx) = parts
            .iter()
            .position(|p| p == "--set-upstream" || p == "-u")
        {
            parts.remove(idx);
            if parts.len() > idx {
                parts.remove(idx);
            }
        } else if let Some(push_idx) = parts.iter().position(|p| p == "push") {
            while parts.len() > push_idx + 1
                && !parts.last().map(|p| p.starts_with('-')).unwrap_or(false)
            {
                parts.pop();
            }
        }
        let base = parts.join(" ");
        vec![replace_argument(
            &base,
            "push",
            &format!("push {}", arguments),
        )]
    }
}

// ---------------------------------------------------------------------------
// apt_invalid_operation

struct AptInvalidOperation;

fn apt_operations(app: &str) -> Vec<String> {
    let output = std::process::Command::new(app)
        .arg("--help")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut in_list = false;
    let mut ops = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if in_list {
            if line.is_empty() {
                if !ops.is_empty() {
                    break;
                }
                continue;
            }
            if let Some(op) = line.split_whitespace().next() {
                ops.push(op.to_string());
            }
        } else if line.starts_with("Basic commands:")
            || line.starts_with("Most used commands:")
            || line.starts_with("Commands:")
        {
            in_list = true;
        }
    }
    ops
}

impl Rule for AptInvalidOperation {
    fn name(&self) -> &'static str {
        "apt_invalid_operation"
    }

    fn matches(&self, cmd: &Command, _ctx: &Context) -> bool {
        let (c, _) = without_sudo(cmd);
        matches!(c.first(), "apt" | "apt-get" | "apt-cache")
            && c.output_lower().contains("invalid operation")
    }

    fn corrections(&self, cmd: &Command, ctx: &Context) -> Vec<String> {
        let (c, had_sudo) = without_sudo(cmd);
        let Some(invalid_operation) = c.output.split_whitespace().last() else {
            return Vec::new();
        };
        if invalid_operation == "uninstall" {
            return with_sudo(vec![c.script.replacen("uninstall", "remove", 1)], had_sudo);
        }
        let operations = apt_operations(c.first());
        let scripts = get_close_matches(
            invalid_operation,
            &operations,
            ctx.settings.num_close_matches,
            0.6,
        )
        .into_iter()
        .map(|new_op| c.script.replacen(invalid_operation, new_op, 1))
        .collect();
        with_sudo(scripts, had_sudo)
    }
}

// ---------------------------------------------------------------------------
// docker_not_command

struct DockerNotCommand;

fn docker_subcommands(parent: &[String]) -> Vec<String> {
    let mut cmd = std::process::Command::new("docker");
    if parent.len() > 1 {
        cmd.args(&parent[1..]);
    }
    let output = cmd
        .arg("--help")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    let err = String::from_utf8_lossy(&output.stderr);
    if !err.trim().is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&err);
    }
    let mut in_list = false;
    let mut ops: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.ends_with("Commands:") {
            in_list = true;
            continue;
        }
        if in_list {
            if line.is_empty() {
                in_list = false;
                continue;
            }
            if let Some(token) = line.split_whitespace().next() {
                let token = token.trim_end_matches('*');
                if !token.is_empty()
                    && token
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                    && !ops.iter().any(|o| o == token)
                {
                    ops.push(token.to_string());
                }
            }
        }
    }
    ops
}

fn cached_docker_subcommands(
    cache: &mut Vec<(Vec<String>, Vec<String>)>,
    parent: &[String],
) -> Vec<String> {
    if let Some((_, ops)) = cache.iter().find(|(p, _)| p == parent) {
        return ops.clone();
    }
    let ops = docker_subcommands(parent);
    cache.push((parent.to_vec(), ops.clone()));
    ops
}

impl DockerNotCommand {
    fn wrong_token_and_parent(
        cmd: &Command,
        cache: &mut Vec<(Vec<String>, Vec<String>)>,
    ) -> Option<(String, Vec<String>)> {
        let lower = cmd.output_lower();
        let mut tokens: Vec<String> = Vec::new();
        for line in cmd.output.lines() {
            let trimmed = line.trim();
            let line_lower = trimmed.to_lowercase();
            if let Some(pos) = line_lower.find("unknown command: docker ") {
                let rest = &trimmed[pos + "unknown command: docker ".len()..];
                tokens = rest.split_whitespace().map(|s| s.to_string()).collect();
                break;
            }
            if let Some(pos) = line_lower.find("docker: '") {
                let rest = &trimmed[pos + "docker: '".len()..];
                if let Some(end) = rest.find('\'') {
                    let wrong = rest[..end].to_string();
                    return Some((wrong, vec!["docker".to_string()]));
                }
            }
            for needle in ["unknown docker command: \"", "unknown command: \""] {
                if let Some(pos) = line_lower.find(needle) {
                    let rest = &trimmed[pos + needle.len()..];
                    if let Some(end) = rest.find('"') {
                        let reported = rest[..end].trim();
                        if needle.starts_with("unknown docker") {
                            let words: Vec<&str> = reported.split_whitespace().collect();
                            if let Some((wrong, parent_words)) = words.split_last() {
                                let mut parent = vec!["docker".to_string()];
                                parent.extend(
                                    parent_words
                                        .iter()
                                        .filter(|w| !w.starts_with('-'))
                                        .map(|w| w.to_string()),
                                );
                                return Some((wrong.to_string(), parent));
                            }
                        } else {
                            let wrong = reported.to_string();
                            let mut parent = vec!["docker".to_string()];
                            for part in cmd.parts.iter().skip(1) {
                                if part == &wrong {
                                    break;
                                }
                                if !part.starts_with('-') {
                                    parent.push(part.clone());
                                }
                            }
                            return Some((wrong, parent));
                        }
                    }
                }
            }
        }
        if tokens.is_empty() {
            // Older Docker versions print the full usage on an invalid command.
            if lower.contains("usage:\tdocker") {
                let non_flags: Vec<String> = cmd
                    .parts
                    .iter()
                    .skip(1)
                    .filter(|p| !p.starts_with('-'))
                    .cloned()
                    .collect();
                if non_flags.len() >= 2 {
                    let wrong = non_flags.last().cloned().unwrap_or_default();
                    return Some((wrong, vec!["docker".to_string()]));
                }
            }
            return None;
        }
        let mut parent = vec!["docker".to_string()];
        for token in tokens {
            let subcommands = cached_docker_subcommands(cache, &parent);
            if subcommands.iter().any(|c| c == &token) {
                parent.push(token);
            } else {
                return Some((token, parent));
            }
        }
        None
    }
}

impl Rule for DockerNotCommand {
    fn name(&self) -> &'static str {
        "docker_not_command"
    }

    fn matches(&self, cmd: &Command, _ctx: &Context) -> bool {
        let (c, _) = without_sudo(cmd);
        if c.first() != "docker" {
            return false;
        }
        let out = c.output_lower();
        out.contains("is not a docker command")
            || out.contains("unknown command: docker")
            || out.contains("unknown docker command:")
            || out.contains("unknown command: \"")
            || out.contains("usage:\tdocker")
    }

    fn corrections(&self, cmd: &Command, ctx: &Context) -> Vec<String> {
        let (c, had_sudo) = without_sudo(cmd);
        let mut cache: Vec<(Vec<String>, Vec<String>)> = Vec::new();
        let Some((wrong, parent)) = Self::wrong_token_and_parent(&c, &mut cache) else {
            return Vec::new();
        };
        let subcommands = cached_docker_subcommands(&mut cache, &parent);
        let cutoff = if wrong.chars().count() <= 2 { 0.5 } else { 0.6 };
        let scripts =
            get_close_matches(&wrong, &subcommands, ctx.settings.num_close_matches, cutoff)
                .into_iter()
                .map(|candidate| replace_argument(&c.script, &wrong, candidate))
                .collect();
        with_sudo(scripts, had_sudo)
    }
}

// ---------------------------------------------------------------------------
// npm_wrong_command

struct NpmWrongCommand;

fn npm_wrong_command(cmd: &Command) -> Option<String> {
    cmd.parts
        .iter()
        .skip(1)
        .find(|part| !part.starts_with('-'))
        .cloned()
}

fn push_command_list(line: &str, out: &mut Vec<String>) {
    for item in line.split(',') {
        let item = item.trim();
        if !item.is_empty() && !out.iter().any(|c| c == item) {
            out.push(item.to_string());
        }
    }
}

fn npm_commands_from_output(output: &str) -> Vec<String> {
    let mut commands = Vec::new();
    let mut in_list = false;
    for line in output.lines() {
        let trimmed = line.trim();
        if !in_list {
            if trimmed.starts_with("where <command> is one of:") {
                in_list = true;
            }
            continue;
        }
        if trimmed.is_empty() {
            break;
        }
        push_command_list(trimmed, &mut commands);
    }
    commands
}

fn npm_suggested_command(output: &str) -> Option<String> {
    let mut lines = output.lines();
    while let Some(line) = lines.next() {
        if line.to_ascii_lowercase().contains("did you mean this?") {
            for suggestion in lines.by_ref() {
                let trimmed = suggestion.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let rest = trimmed.strip_prefix("npm ").unwrap_or(trimmed);
                if let Some(command) = rest.split_whitespace().next() {
                    return Some(command.to_string());
                }
            }
        }
    }
    None
}

fn npm_help_commands() -> Vec<String> {
    let output = std::process::Command::new("npm")
        .arg("--help")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut commands = Vec::new();
    let mut in_list = false;
    for raw in text.lines() {
        let line = raw.trim();
        if !in_list {
            if line.starts_with("All commands:") {
                in_list = true;
            }
            continue;
        }
        if line.is_empty() {
            if !commands.is_empty() {
                break;
            }
            continue;
        }
        push_command_list(line, &mut commands);
    }
    commands
}

impl Rule for NpmWrongCommand {
    fn name(&self) -> &'static str {
        "npm_wrong_command"
    }

    fn matches(&self, cmd: &Command, _ctx: &Context) -> bool {
        let (c, _) = without_sudo(cmd);
        if c.first() != "npm" || npm_wrong_command(&c).is_none() {
            return false;
        }
        let out = c.output_lower();
        out.contains("where <command> is one of:") || out.contains("unknown command")
    }

    fn corrections(&self, cmd: &Command, _ctx: &Context) -> Vec<String> {
        let (c, had_sudo) = without_sudo(cmd);
        let Some(wrong) = npm_wrong_command(&c) else {
            return Vec::new();
        };
        let mut commands = npm_commands_from_output(&c.output);
        if let Some(suggested) = npm_suggested_command(&c.output) {
            if !commands.iter().any(|c| c == &suggested) {
                commands.insert(0, suggested);
            }
        }
        if commands.is_empty() || get_closest(&wrong, &commands).is_none() {
            for command in npm_help_commands() {
                if !commands.iter().any(|c| c == &command) {
                    commands.push(command);
                }
            }
        }
        let Some(fixed) = get_closest(&wrong, &commands) else {
            return Vec::new();
        };
        let script = replace_argument(&c.script, &wrong, fixed);
        if script == c.script {
            return Vec::new();
        }
        with_sudo(vec![script], had_sudo)
    }
}

// ---------------------------------------------------------------------------
// pip_unknown_command

struct PipUnknownCommand;

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

fn quoted_after(haystack: &str, marker: &str) -> Option<String> {
    let pos = find_ascii_case_insensitive(haystack, marker)?;
    let rest = &haystack[pos + marker.len()..];
    let start = rest.find('"')?;
    let after = &rest[start + 1..];
    let end = after.find('"')?;
    Some(after[..end].to_string())
}

fn pip_error_commands(output: &str) -> Option<(String, String)> {
    let lower = output.to_ascii_lowercase();
    if !(lower.contains("unknown command") && lower.contains("maybe you meant")) {
        return None;
    }
    let broken = quoted_after(output, "unknown command")?;
    let suggested = quoted_after(output, "maybe you meant")?;
    Some((broken, suggested))
}

impl Rule for PipUnknownCommand {
    fn name(&self) -> &'static str {
        "pip_unknown_command"
    }

    fn matches(&self, cmd: &Command, _ctx: &Context) -> bool {
        let (c, _) = without_sudo(cmd);
        if !matches!(c.first(), "pip" | "pip2" | "pip3") {
            return false;
        }
        let out = c.output_lower();
        out.contains("unknown command") && out.contains("maybe you meant")
    }

    fn corrections(&self, cmd: &Command, _ctx: &Context) -> Vec<String> {
        let (c, had_sudo) = without_sudo(cmd);
        let Some((broken, suggested)) = pip_error_commands(&c.output) else {
            return Vec::new();
        };
        let script = replace_argument(&c.script, &broken, &suggested);
        if script == c.script {
            return Vec::new();
        }
        with_sudo(vec![script], had_sudo)
    }
}

// ---------------------------------------------------------------------------
// no_command

struct NoCommand;

impl Rule for NoCommand {
    fn name(&self) -> &'static str {
        "no_command"
    }

    fn priority(&self) -> i32 {
        3000
    }

    fn matches(&self, cmd: &Command, ctx: &Context) -> bool {
        let (c, _) = without_sudo(cmd);
        if c.first().is_empty() || which(c.first(), &ctx.settings).is_some() {
            return false;
        }
        let out = c.output_lower();
        if !(out.contains("not found") || out.contains("is not recognized as")) {
            return false;
        }
        !get_close_matches(
            c.first(),
            &ctx.executables,
            ctx.settings.num_close_matches,
            0.6,
        )
        .is_empty()
    }

    fn corrections(&self, cmd: &Command, ctx: &Context) -> Vec<String> {
        let (c, had_sudo) = without_sudo(cmd);
        let old_command = c.first().to_string();
        if old_command.is_empty() {
            return Vec::new();
        }
        let mut new_cmds: Vec<String> = Vec::new();

        let mut used = Vec::new();
        for line in &ctx.history {
            if line == &cmd.script || line == &ctx.alias {
                continue;
            }
            if let Some(token) = line.split_whitespace().next() {
                used.push(token.to_string());
            }
        }
        if let Some(closest) = get_closest(&old_command, &used) {
            new_cmds.push(closest.clone());
        }
        for candidate in get_close_matches(
            &old_command,
            &ctx.executables,
            ctx.settings.num_close_matches,
            0.6,
        ) {
            if !new_cmds.contains(candidate) {
                new_cmds.push(candidate.clone());
            }
        }
        let scripts = new_cmds
            .into_iter()
            .map(|new_cmd| c.script.replacen(&old_command, &new_cmd, 1))
            .collect();
        with_sudo(scripts, had_sudo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;

    fn test_ctx() -> Context {
        Context {
            settings: Settings::default(),
            executables: Vec::new(),
            history: Vec::new(),
            alias: "fuck".to_string(),
        }
    }

    fn cmd(script: &str, output: &str) -> Command {
        Command::new(script.to_string(), output.to_string())
    }

    #[test]
    fn replace_argument_handles_start_middle_and_parentheses() {
        assert_eq!(
            replace_argument("git push", "push", "push -u"),
            "git push -u"
        );
        assert_eq!(
            replace_argument("docker image lss foo", "lss", "ls"),
            "docker image ls foo"
        );
        assert_eq!(replace_argument("cd foo", "foo", "bar"), "cd bar");
    }

    #[test]
    fn sudo_rule() {
        let rule = Sudo;
        let ctx = test_ctx();
        let c = cmd("cat /etc/shadow", "cat: /etc/shadow: Permission denied");
        assert!(rule.matches(&c, &ctx));
        assert_eq!(rule.corrections(&c, &ctx), vec!["sudo cat /etc/shadow"]);
        let already = cmd("sudo apt update", "Permission denied");
        assert!(!rule.matches(&already, &ctx));
    }

    #[test]
    fn cd_parent_and_python_rules() {
        let ctx = test_ctx();
        assert!(CdParent.matches(&cmd("cd..", ""), &ctx));
        let py = cmd("foo.py", "bash: foo.py: command not found");
        assert!(PythonCommand.matches(&py, &ctx));
        assert_eq!(PythonCommand.corrections(&py, &ctx), vec!["python foo.py"]);
    }

    #[test]
    fn no_command_rule() {
        let rule = NoCommand;
        let mut ctx = test_ctx();
        ctx.executables = vec!["zqxjkv_thefuck_tes".to_string()];
        let c = cmd(
            "zqxjkv_thefuck_test status",
            "bash: zqxjkv_thefuck_test: command not found",
        );
        assert!(rule.matches(&c, &ctx));
        assert_eq!(
            rule.corrections(&c, &ctx),
            vec!["zqxjkv_thefuck_tes status"]
        );
    }

    #[test]
    fn apt_and_docker_rules_match_errors() {
        let ctx = test_ctx();
        assert!(AptInvalidOperation.matches(
            &cmd("apt updatee", "Error: Invalid operation updatee"),
            &ctx
        ));
        assert!(DockerNotCommand.matches(
            &cmd(
                "docker pa",
                "docker: unknown command: docker pa\n\nRun 'docker --help' for more information"
            ),
            &ctx
        ));
        assert!(DockerNotCommand.matches(
            &cmd(
                "docker image lss",
                "docker: unknown command: docker image lss"
            ),
            &ctx
        ));
    }

    #[test]
    fn npm_wrong_command_rule() {
        let ctx = test_ctx();
        let old_output = "npm <command>\n\nwhere <command> is one of:\n    access, adduser, audit, install, uninstall, update\n\nnpm@6.14.0 /usr/lib/node_modules/npm";
        let c = cmd("npm instal", old_output);
        assert!(NpmWrongCommand.matches(&c, &ctx));
        assert_eq!(NpmWrongCommand.corrections(&c, &ctx), vec!["npm install"]);

        let modern_output = "Unknown command: \"instalx\"\n\n\nDid you mean this?\n  npm install # Install a package\nTo see a list of supported npm commands, run:\n  npm help";
        let c = cmd("npm instalx foo", modern_output);
        assert!(NpmWrongCommand.matches(&c, &ctx));
        assert_eq!(
            NpmWrongCommand.corrections(&c, &ctx),
            vec!["npm install foo"]
        );

        let c = cmd("sudo npm instalx", modern_output);
        assert_eq!(
            NpmWrongCommand.corrections(&c, &ctx),
            vec!["sudo npm install"]
        );
        assert!(!NpmWrongCommand.matches(&cmd("npm install", "up to date"), &ctx));
    }

    #[test]
    fn pip_unknown_command_rule() {
        let ctx = test_ctx();
        let output = "ERROR: unknown command \"instal\" - maybe you meant \"install\"";
        let c = cmd("pip instal foo", output);
        assert!(PipUnknownCommand.matches(&c, &ctx));
        assert_eq!(
            PipUnknownCommand.corrections(&c, &ctx),
            vec!["pip install foo"]
        );

        let c = cmd("sudo pip3 instal", output);
        assert!(PipUnknownCommand.matches(&c, &ctx));
        assert_eq!(
            PipUnknownCommand.corrections(&c, &ctx),
            vec!["sudo pip3 install"]
        );
        assert!(!PipUnknownCommand.matches(&cmd("pip install", "ok"), &ctx));
    }
}
