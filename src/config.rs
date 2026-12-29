use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Settings {
    pub rules: Option<Vec<String>>,
    pub exclude_rules: Vec<String>,
    pub wait_command: u64,
    pub require_confirmation: bool,
    pub no_colors: bool,
    pub debug: bool,
    pub priority: HashMap<String, i32>,
    pub history_limit: Option<usize>,
    pub alter_history: bool,
    pub wait_slow_command: u64,
    pub slow_commands: Vec<String>,
    pub repeat: bool,
    pub instant_mode: bool,
    pub num_close_matches: usize,
    pub env: HashMap<String, String>,
    pub excluded_search_path_prefixes: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        let mut env = HashMap::new();
        env.insert("LC_ALL".into(), "C".into());
        env.insert("LANG".into(), "C".into());
        env.insert("GIT_TRACE".into(), "1".into());
        Settings {
            rules: None,
            exclude_rules: Vec::new(),
            wait_command: 3,
            require_confirmation: true,
            no_colors: false,
            debug: false,
            priority: HashMap::new(),
            history_limit: None,
            alter_history: true,
            wait_slow_command: 15,
            slow_commands: vec![
                "lein".into(),
                "react-native".into(),
                "gradle".into(),
                "./gradlew".into(),
                "vagrant".into(),
            ],
            repeat: false,
            instant_mode: false,
            num_close_matches: 3,
            env,
            excluded_search_path_prefixes: Vec::new(),
        }
    }
}

impl Settings {
    pub fn load() -> Settings {
        let mut s = Settings::default();
        if let Some(path) = settings_path() {
            if let Ok(text) = fs::read_to_string(&path) {
                s.apply_source(&text);
            }
        }
        s.apply_env();
        s
    }

    fn apply_source(&mut self, text: &str) {
        let mut vars: HashMap<String, String> = HashMap::new();
        for line in logical_lines(text) {
            let Some((key, value)) = parse_assignment(&line) else {
                continue;
            };
            if is_setting_key(&key) {
                self.apply_with_vars(&key, &value, &vars);
            } else {
                vars.insert(key, value);
            }
        }
    }

    fn apply_env(&mut self) {
        if let Ok(v) = env::var("THEFUCK_RULES") {
            let mut rules = Vec::new();
            for part in v.split(':') {
                if part == "DEFAULT_RULES" {
                    rules.extend(["ALL_ENABLED".to_string()]);
                } else if !part.is_empty() {
                    rules.push(part.to_string());
                }
            }
            self.rules = Some(rules);
        }
        if let Ok(v) = env::var("THEFUCK_EXCLUDE_RULES") {
            self.exclude_rules = split_colon(&v);
        }
        if let Ok(v) = env::var("THEFUCK_WAIT_COMMAND") {
            if let Ok(n) = v.parse() {
                self.wait_command = n;
            }
        }
        if let Ok(v) = env::var("THEFUCK_REQUIRE_CONFIRMATION") {
            self.require_confirmation = v.eq_ignore_ascii_case("true");
        }
        if let Ok(v) = env::var("THEFUCK_NO_COLORS") {
            self.no_colors = v.eq_ignore_ascii_case("true");
        }
        if let Ok(v) = env::var("THEFUCK_DEBUG") {
            self.debug = v.eq_ignore_ascii_case("true");
        }
        if let Ok(v) = env::var("THEFUCK_PRIORITY") {
            for part in v.split(':') {
                if let Some((name, prio)) = part.split_once('=') {
                    if let Ok(p) = prio.parse() {
                        self.priority.insert(name.to_string(), p);
                    }
                }
            }
        }
        if let Ok(v) = env::var("THEFUCK_HISTORY_LIMIT") {
            if let Ok(n) = v.parse() {
                self.history_limit = Some(n);
            }
        }
        if let Ok(v) = env::var("THEFUCK_ALTER_HISTORY") {
            self.alter_history = v.eq_ignore_ascii_case("true");
        }
        if let Ok(v) = env::var("THEFUCK_WAIT_SLOW_COMMAND") {
            if let Ok(n) = v.parse() {
                self.wait_slow_command = n;
            }
        }
        if let Ok(v) = env::var("THEFUCK_SLOW_COMMANDS") {
            self.slow_commands = split_colon(&v);
        }
        if let Ok(v) = env::var("THEFUCK_REPEAT") {
            self.repeat = v.eq_ignore_ascii_case("true");
        }
        if let Ok(v) = env::var("THEFUCK_INSTANT_MODE") {
            self.instant_mode = v.eq_ignore_ascii_case("true");
        }
        if let Ok(v) = env::var("THEFUCK_NUM_CLOSE_MATCHES") {
            if let Ok(n) = v.parse() {
                self.num_close_matches = n;
            }
        }
        if let Ok(v) = env::var("THEFUCK_EXCLUDED_SEARCH_PATH_PREFIXES") {
            self.excluded_search_path_prefixes = split_colon(&v);
        }
    }

    #[cfg(test)]
    fn apply(&mut self, key: &str, raw: &str) {
        self.apply_with_vars(key, raw, &HashMap::new());
    }

    fn apply_with_vars(&mut self, key: &str, raw: &str, vars: &HashMap<String, String>) {
        let v = eval_expr(raw, vars, 0);
        match key {
            "rules" => {
                self.rules = Some(v.list().unwrap_or_default());
                if let Some(r) = &mut self.rules {
                    if r.iter().any(|x| x == "ALL_ENABLED") {
                        self.rules = None;
                    }
                }
            }
            "exclude_rules" => self.exclude_rules = v.list().unwrap_or_default(),
            "wait_command" => {
                if let Some(n) = v.int() {
                    self.wait_command = n.max(0) as u64;
                }
            }
            "require_confirmation" => {
                if let Some(b) = v.boolean() {
                    self.require_confirmation = b;
                }
            }
            "no_colors" => {
                if let Some(b) = v.boolean() {
                    self.no_colors = b;
                }
            }
            "debug" => {
                if let Some(b) = v.boolean() {
                    self.debug = b;
                }
            }
            "priority" => {
                if let Some(map) = v.dict() {
                    for (k, val) in map {
                        if let Some(p) = parse_value(&val).int() {
                            self.priority.insert(k, p as i32);
                        }
                    }
                }
            }
            "history_limit" => {
                if raw.trim() != "None" {
                    self.history_limit = v.int().map(|n| n.max(0) as usize);
                }
            }
            "alter_history" => {
                if let Some(b) = v.boolean() {
                    self.alter_history = b;
                }
            }
            "wait_slow_command" => {
                if let Some(n) = v.int() {
                    self.wait_slow_command = n.max(0) as u64;
                }
            }
            "slow_commands" => self.slow_commands = v.list().unwrap_or_default(),
            "repeat" => {
                if let Some(b) = v.boolean() {
                    self.repeat = b;
                }
            }
            "instant_mode" => {
                if let Some(b) = v.boolean() {
                    self.instant_mode = b;
                }
            }
            "num_close_matches" => {
                if let Some(n) = v.int() {
                    self.num_close_matches = n.max(0) as usize;
                }
            }
            "env" => {
                if let Some(map) = v.dict() {
                    for (k, val) in map {
                        if let Some(s) = parse_value(&val).string() {
                            self.env.insert(k, s);
                        }
                    }
                }
            }
            "excluded_search_path_prefixes" => {
                self.excluded_search_path_prefixes = v.list().unwrap_or_default();
            }
            _ => {}
        }
    }

    pub fn include_path(&self, path: &str) -> bool {
        !self
            .excluded_search_path_prefixes
            .iter()
            .any(|prefix| path.starts_with(prefix.as_str()))
    }
}

fn settings_path() -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("thefuck").join("settings.py"))
}

fn split_colon(s: &str) -> Vec<String> {
    s.split(':')
        .filter(|p| !p.is_empty())
        .map(|p| p.to_string())
        .collect()
}

fn is_setting_key(key: &str) -> bool {
    matches!(
        key,
        "rules"
            | "exclude_rules"
            | "wait_command"
            | "require_confirmation"
            | "no_colors"
            | "debug"
            | "priority"
            | "history_limit"
            | "alter_history"
            | "wait_slow_command"
            | "slow_commands"
            | "repeat"
            | "instant_mode"
            | "num_close_matches"
            | "env"
            | "excluded_search_path_prefixes"
    )
}

/// Joins physical lines into logical statements: bracketed expressions may
/// span multiple lines, `#` comments are removed outside strings, and a
/// trailing backslash continues a line.
fn logical_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut depth = 0i32;
    let mut escaped = false;
    let mut comment = false;
    for ch in text.chars() {
        if comment {
            if ch == '\n' {
                comment = false;
                if quote.is_none() && depth <= 0 {
                    flush_logical(&mut out, &mut cur);
                } else {
                    cur.push(' ');
                }
            }
            continue;
        }
        if escaped {
            if ch == '\n' {
                // explicit line continuation outside a string
            } else {
                cur.push(ch);
            }
            escaped = false;
            continue;
        }
        if ch == '\\' && quote.is_none() {
            escaped = true;
            continue;
        }
        if ch == '\\' && quote.is_some() {
            cur.push(ch);
            escaped = true;
            continue;
        }
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                    cur.push(ch);
                } else if ch == '\n' {
                    cur.push(' ');
                } else {
                    cur.push(ch);
                }
            }
            None => match ch {
                '#' => comment = true,
                '\'' | '"' => {
                    quote = Some(ch);
                    cur.push(ch);
                }
                '[' | '{' | '(' => {
                    depth += 1;
                    cur.push(ch);
                }
                ']' | '}' | ')' => {
                    depth -= 1;
                    cur.push(ch);
                }
                '\n' => {
                    if depth > 0 {
                        cur.push(' ');
                    } else {
                        flush_logical(&mut out, &mut cur);
                    }
                }
                c => cur.push(c),
            },
        }
    }
    flush_logical(&mut out, &mut cur);
    out
}

fn flush_logical(out: &mut Vec<String>, cur: &mut String) {
    let trimmed = cur.trim();
    if !trimmed.is_empty() {
        out.push(trimmed.to_string());
    }
    cur.clear();
}

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Evaluates a literal or a simple expression built from literals, variable
/// names, and top-level `+` concatenation. Anything else becomes `Other`.
fn eval_expr(raw: &str, vars: &HashMap<String, String>, depth: usize) -> Value {
    if depth > 16 {
        return Value::Other;
    }
    let parts = split_top_level(raw, '+');
    if parts.len() > 1 {
        let mut combined: Option<Value> = None;
        for part in &parts {
            let val = eval_expr(part, vars, depth + 1);
            combined = match (combined, val) {
                (None, v) => Some(v),
                (Some(Value::List(mut a)), Value::List(b)) => {
                    a.extend(b);
                    Some(Value::List(a))
                }
                (Some(Value::Str(a)), Value::Str(b)) => Some(Value::Str(a + &b)),
                _ => return Value::Other,
            };
        }
        return combined.unwrap_or(Value::Other);
    }
    let s = raw.trim();
    if is_identifier(s) {
        if let Some(value) = vars.get(s) {
            return eval_expr(value, vars, depth + 1);
        }
    }
    parse_value(s)
}

fn parse_assignment(line: &str) -> Option<(String, String)> {
    let line = strip_comment(line);
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let (name, value) = trimmed.split_once('=')?;
    let name = name.trim();
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || name.is_empty() {
        return None;
    }
    Some((name.to_string(), value.trim().to_string()))
}

fn strip_comment(line: &str) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in line.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && quote.is_some() {
            out.push(ch);
            escaped = true;
            continue;
        }
        match quote {
            Some(q) => {
                out.push(ch);
                if ch == q {
                    quote = None;
                }
            }
            None => {
                if ch == '#' {
                    break;
                }
                if ch == '\'' || ch == '"' {
                    quote = Some(ch);
                }
                out.push(ch);
            }
        }
    }
    out
}

#[derive(Debug, Clone)]
enum Value {
    Str(String),
    Int(i64),
    Bool(bool),
    List(Vec<String>),
    Dict(Vec<(String, String)>),
    Other,
}

impl Value {
    fn string(&self) -> Option<String> {
        match self {
            Value::Str(s) => Some(s.clone()),
            Value::Int(n) => Some(n.to_string()),
            Value::Bool(b) => Some(if *b { "True" } else { "False" }.into()),
            Value::Other => None,
            _ => None,
        }
    }
    fn int(&self) -> Option<i64> {
        match self {
            Value::Int(n) => Some(*n),
            Value::Str(s) => s.parse().ok(),
            _ => None,
        }
    }
    fn boolean(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            Value::Str(s) if s.eq_ignore_ascii_case("true") => Some(true),
            Value::Str(s) if s.eq_ignore_ascii_case("false") => Some(false),
            _ => None,
        }
    }
    fn list(&self) -> Option<Vec<String>> {
        match self {
            Value::List(items) => Some(
                items
                    .iter()
                    .filter_map(|i| parse_value(i).string())
                    .collect(),
            ),
            _ => None,
        }
    }
    fn dict(&self) -> Option<Vec<(String, String)>> {
        match self {
            Value::Dict(items) => Some(items.clone()),
            _ => None,
        }
    }
}

fn parse_value(raw: &str) -> Value {
    let s = raw.trim();
    if let Some(inner) = s.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
        return Value::List(split_top_level(inner, ','));
    }
    if let Some(inner) = s.strip_prefix('{').and_then(|x| x.strip_suffix('}')) {
        let mut pairs = Vec::new();
        for part in split_top_level(inner, ',') {
            if let Some((k, v)) = split_top_level_once(&part, ':') {
                let key = parse_value(&k)
                    .string()
                    .unwrap_or_else(|| k.trim().to_string());
                pairs.push((key, v.trim().to_string()));
            }
        }
        return Value::Dict(pairs);
    }
    if (s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2)
        || (s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
    {
        let inner = &s[1..s.len() - 1];
        return Value::Str(unescape(inner));
    }
    if s == "True" {
        return Value::Bool(true);
    }
    if s == "False" {
        return Value::Bool(false);
    }
    if let Ok(n) = s.parse::<i64>() {
        return Value::Int(n);
    }
    if s == "None" || s.is_empty() {
        return Value::Other;
    }
    Value::Str(s.to_string())
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn split_top_level(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut depth = 0i32;
    let mut escaped = false;
    for ch in s.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && quote.is_some() {
            cur.push(ch);
            escaped = true;
            continue;
        }
        match quote {
            Some(q) => {
                cur.push(ch);
                if ch == q {
                    quote = None;
                }
            }
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    cur.push(ch);
                }
                '[' | '{' | '(' => {
                    depth += 1;
                    cur.push(ch);
                }
                ']' | '}' | ')' => {
                    depth -= 1;
                    cur.push(ch);
                }
                c if c == sep && depth == 0 => {
                    if !cur.trim().is_empty() {
                        out.push(cur.trim().to_string());
                    }
                    cur.clear();
                }
                _ => cur.push(ch),
            },
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn split_top_level_once(s: &str, sep: char) -> Option<(String, String)> {
    let mut quote: Option<char> = None;
    let mut depth = 0i32;
    let mut escaped = false;
    for (idx, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && quote.is_some() {
            escaped = true;
            continue;
        }
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                }
            }
            None => match ch {
                '\'' | '"' => quote = Some(ch),
                '[' | '{' | '(' => depth += 1,
                ']' | '}' | ')' => depth -= 1,
                c if c == sep && depth == 0 => {
                    return Some((s[..idx].to_string(), s[idx + ch.len_utf8()..].to_string()));
                }
                _ => {}
            },
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_assignments_and_comments() {
        let (k, v) = parse_assignment("rules = ['sudo', 'no_command'] # only these").unwrap();
        assert_eq!(k, "rules");
        assert_eq!(v, "['sudo', 'no_command']");
        assert!(parse_assignment("not a valid line").is_none());
        let (_, v2) = parse_assignment("env = {'A': 'x#y'} # trailing").unwrap();
        assert_eq!(v2, "{'A': 'x#y'}");
    }

    #[test]
    fn parses_values() {
        let v = parse_value("['sudo', 'no_command']");
        assert_eq!(v.list().unwrap(), vec!["sudo", "no_command"]);
        let d = parse_value("{'LC_ALL': 'C'}");
        assert_eq!(
            d.dict().unwrap(),
            vec![("LC_ALL".to_string(), "'C'".to_string())]
        );
        assert_eq!(parse_value("True").boolean(), Some(true));
        assert_eq!(parse_value("False").boolean(), Some(false));
        assert_eq!(parse_value("-3").int(), Some(-3));
        assert_eq!(parse_value("'a\\nb'").string().as_deref(), Some("a\nb"));
    }

    #[test]
    fn applies_settings() {
        let mut s = Settings::default();
        s.apply("rules", "['sudo', 'no_command']");
        assert_eq!(
            s.rules,
            Some(vec!["sudo".to_string(), "no_command".to_string()])
        );
        s.apply("rules", "['ALL_ENABLED']");
        assert!(s.rules.is_none());

        s.apply("exclude_rules", "['cd_parent']");
        assert_eq!(s.exclude_rules, vec!["cd_parent"]);
        s.apply("wait_command", "-5");
        assert_eq!(s.wait_command, 0);
        s.apply("require_confirmation", "False");
        assert!(!s.require_confirmation);
        s.apply("num_close_matches", "5");
        assert_eq!(s.num_close_matches, 5);

        s.apply("env", "{'LC_ALL': 'C', 'GIT_TRACE': '1'}");
        assert_eq!(s.env.get("LC_ALL").map(String::as_str), Some("C"));
        assert_eq!(s.env.get("GIT_TRACE").map(String::as_str), Some("1"));

        s.apply("excluded_search_path_prefixes", "['/mnt', '/media']");
        assert!(!s.include_path("/mnt/c"));
        assert!(s.include_path("/usr/bin"));
    }

    #[test]
    fn logical_lines_join_brackets_and_strip_comments() {
        let text = "# comment\nrules = [\n  'sudo',  # inline\n  'no_command',\n]\nwait_command = 5 # tail\nname = 'a # b'\n";
        let lines = logical_lines(text);
        assert_eq!(
            lines,
            vec![
                "rules = [   'sudo',     'no_command', ]",
                "wait_command = 5",
                "name = 'a # b'"
            ]
        );
    }

    #[test]
    fn apply_source_supports_multiline_vars_and_concatenation() {
        let text = "\
base = ['sudo', 'no_command']
extra = [
    'cd_parent',
    'mkdir_p',
]
rules = base + extra
wait_command = 7
require_confirmation = False
no_colors = True
";
        let mut s = Settings::default();
        s.apply_source(text);
        assert_eq!(
            s.rules,
            Some(vec![
                "sudo".to_string(),
                "no_command".to_string(),
                "cd_parent".to_string(),
                "mkdir_p".to_string()
            ])
        );
        assert_eq!(s.wait_command, 7);
        assert!(!s.require_confirmation);
        assert!(s.no_colors);
    }

    #[test]
    fn eval_expr_handles_variables_and_unsupported_expressions() {
        let mut vars = HashMap::new();
        vars.insert("a".to_string(), "['x']".to_string());
        vars.insert("b".to_string(), "a + ['y']".to_string());
        assert_eq!(
            eval_expr("b", &vars, 0).list().unwrap(),
            vec!["x".to_string(), "y".to_string()]
        );
        assert!(eval_expr("os.path.join('a', 'b')", &vars, 0)
            .list()
            .is_none());
        assert!(matches!(eval_expr("a", &vars, 20), Value::Other));
    }
}
