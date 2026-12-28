use std::collections::HashMap;
use std::env;
use std::path::Path;

pub fn current_shell() -> String {
    if let Ok(s) = env::var("TF_SHELL") {
        let s = s.trim().to_lowercase();
        if !s.is_empty() {
            return s;
        }
    }
    if let Ok(s) = env::var("SHELL") {
        if let Some(name) = Path::new(&s).file_name().and_then(|n| n.to_str()) {
            return name.to_lowercase();
        }
    }
    "bash".to_string()
}

pub fn alias_function(exe: &str, alias: &str, alter_history: bool) -> String {
    let shell = current_shell();
    let alter = if alter_history {
        "history -s $TF_CMD;".to_string()
    } else {
        String::new()
    };
    let shell_name = if shell.contains("zsh") { "zsh" } else { "bash" };
    format!(
        r#"
            function {alias} () {{
                TF_PYTHONIOENCODING=$PYTHONIOENCODING;
                export TF_SHELL={shell_name};
                export TF_ALIAS={alias};
                export TF_SHELL_ALIASES=$(alias);
                export TF_HISTORY=$(fc -ln -10);
                export PYTHONIOENCODING=utf-8;
                TF_CMD=$(
                    {exe} THEFUCK_ARGUMENT_PLACEHOLDER "$@"
                ) && eval "$TF_CMD";
                unset TF_HISTORY;
                export PYTHONIOENCODING=$TF_PYTHONIOENCODING;
                {alter}
            }}
        "#,
        alias = alias,
        exe = shell_quote(exe),
        shell_name = shell_name,
        alter = alter,
    )
}

fn shell_quote(s: &str) -> String {
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+:=@%".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

pub fn split_command(script: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut has_cur = false;
    let mut chars = script.chars().peekable();
    let mut quote: Option<char> = None;
    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else if ch == '\\' && q == '"' {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            } else {
                cur.push(ch);
            }
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                has_cur = true;
            }
            '\\' => {
                if let Some(next) = chars.next() {
                    cur.push(next);
                    has_cur = true;
                }
            }
            c if c.is_whitespace() => {
                if has_cur {
                    parts.push(std::mem::take(&mut cur));
                    has_cur = false;
                }
            }
            '&' | '|' | ';' => {
                if has_cur {
                    parts.push(std::mem::take(&mut cur));
                    has_cur = false;
                }
                if let Some(next) = chars.peek() {
                    if *next == ch && (ch == '&' || ch == '|') {
                        let mut op = String::new();
                        op.push(ch);
                        op.push(*next);
                        chars.next();
                        if !parts.is_empty() && (op == "&&" || op == "||" || op == ";;") {
                            // keep operator as its own token
                        }
                        parts.push(op);
                    } else {
                        parts.push(ch.to_string());
                    }
                } else {
                    parts.push(ch.to_string());
                }
            }
            c => {
                cur.push(c);
                has_cur = true;
            }
        }
    }
    if has_cur {
        parts.push(cur);
    }
    parts
}

pub fn get_aliases() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let raw = env::var("TF_SHELL_ALIASES").unwrap_or_default();
    for line in raw.lines() {
        let line = line.trim();
        let line = line.strip_prefix("alias ").unwrap_or(line);
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        let mut value = value.trim();
        if value.len() >= 2 {
            let bytes = value.as_bytes();
            let first = bytes[0] as char;
            let last = bytes[value.len() - 1] as char;
            if (first == '\'' && last == '\'') || (first == '"' && last == '"') {
                value = &value[1..value.len() - 1];
            }
        }
        if !name.is_empty() && !value.is_empty() {
            map.insert(name.to_string(), value.replace("\\'", "'"));
        }
    }
    map
}

pub fn expand_aliases(script: &str) -> String {
    let aliases = get_aliases();
    if aliases.is_empty() {
        return script.to_string();
    }
    let mut result = script.to_string();
    for _ in 0..10 {
        let parts = split_command(&result);
        let Some(first) = parts.first() else {
            break;
        };
        let Some(value) = aliases.get(first) else {
            break;
        };
        // Replace the first occurrence of the alias token, preserving the rest.
        let trimmed = result.trim_start();
        if let Some(rest) = trimmed.strip_prefix(first) {
            result = format!("{}{}", value, rest);
        } else {
            break;
        }
    }
    result
}

pub fn get_alias_name() -> String {
    env::var("TF_ALIAS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "fuck".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_commands_with_quotes_and_operators() {
        assert_eq!(
            split_command("git commit -m 'hello world'"),
            vec!["git", "commit", "-m", "hello world"]
        );
        assert_eq!(
            split_command("cd foo && ls | wc -l"),
            vec!["cd", "foo", "&&", "ls", "|", "wc", "-l"]
        );
        assert_eq!(
            split_command(r#"echo "a \"b\" c""#),
            vec!["echo", "a \"b\" c"]
        );
    }

    #[test]
    fn quotes_paths_for_alias_output() {
        assert_eq!(shell_quote("/usr/bin/thefuck-rs"), "/usr/bin/thefuck-rs");
        assert_eq!(
            shell_quote("/home/a b/thefuck-rs"),
            "'/home/a b/thefuck-rs'"
        );
        assert_eq!(
            shell_quote("/home/a'b/thefuck-rs"),
            "'/home/a'\\''b/thefuck-rs'"
        );
    }

    #[test]
    fn alias_function_includes_history_only_when_enabled() {
        let with_history = alias_function("/usr/bin/thefuck-rs", "fuck", true);
        assert!(with_history.contains("function fuck ()"));
        assert!(with_history.contains("history -s $TF_CMD;"));
        let without_history = alias_function("/usr/bin/thefuck-rs", "fuck", false);
        assert!(!without_history.contains("history -s $TF_CMD;"));
    }
}
