//! What makes a terminal (or a single command) use an account: environment variables.

use crate::Account;
use std::path::Path;

/// The shells gitsession writes scripts for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// sh, bash, zsh and the like.
    Posix,
    Fish,
    PowerShell,
}

impl Shell {
    pub fn parse(name: &str) -> Option<Self> {
        let name = name.trim().to_lowercase();
        let base = name.rsplit(['/', '\\']).next().unwrap_or(&name);
        let base = base.trim_end_matches(".exe");
        match base {
            "sh" | "bash" | "zsh" | "dash" | "ksh" | "posix" => Some(Self::Posix),
            "fish" => Some(Self::Fish),
            "pwsh" | "powershell" => Some(Self::PowerShell),
            _ => None,
        }
    }

    /// The shell this terminal runs, from `$SHELL` (PowerShell on Windows).
    pub fn current() -> Self {
        if let Some(s) = std::env::var("SHELL").ok().and_then(|s| Self::parse(&s)) {
            return s;
        }
        if cfg!(windows) {
            Self::PowerShell
        } else {
            Self::Posix
        }
    }
}

/// `text` quoted for a POSIX shell: inside single quotes.
pub fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// git configuration, as `GIT_CONFIG_*` variables (git 2.31 and later). They come after
/// every configuration file, so they win over them.
fn config_vars(entries: &[(String, String)]) -> Vec<(String, String)> {
    let mut vars = vec![("GIT_CONFIG_COUNT".to_string(), entries.len().to_string())];
    for (i, (key, value)) in entries.iter().enumerate() {
        vars.push((format!("GIT_CONFIG_KEY_{i}"), key.clone()));
        vars.push((format!("GIT_CONFIG_VALUE_{i}"), value.clone()));
    }
    vars
}

/// The configuration both kinds of session share: who commits, and who answers for the
/// account's host. The empty helper first clears the helpers set in configuration files
/// (the Keychain's, for one) for that host only: other hosts work as before.
fn config(account: &Account, helper: String) -> Vec<(String, String)> {
    let scope = format!("credential.https://{}.helper", account.host);
    vec![
        (scope.clone(), String::new()),
        (scope, helper),
        (
            format!("credential.https://{}.username", account.host),
            account.username.clone(),
        ),
        ("user.name".to_string(), account.name.clone()),
        ("user.email".to_string(), account.email.clone()),
    ]
}

fn ssh_command(account: &Account) -> Option<String> {
    account
        .ssh_key
        .as_ref()
        .map(|key| format!("ssh -i {} -o IdentitiesOnly=yes", sh_quote(key)))
}

/// The variables that make a terminal use `account`. git asks `exe` (this program) for
/// the token when it needs it, so the token itself is never in the terminal's environment.
pub fn terminal_env(account: &Account, exe: &Path) -> Vec<(String, String)> {
    let helper = format!(
        "!{} credential --account {}",
        sh_quote(&exe.to_string_lossy()),
        sh_quote(&account.id)
    );
    let mut vars = vec![("GITSESSION_ACCOUNT".to_string(), account.id.clone())];
    vars.extend(config_vars(&config(account, helper)));
    if let Some(ssh) = ssh_command(account) {
        vars.push(("GIT_SSH_COMMAND".to_string(), ssh));
    }
    let names: Vec<&str> = vars.iter().map(|(k, _)| k.as_str()).collect();
    let list = names.join(" ");
    vars.push(("GITSESSION_VARS".to_string(), list));
    vars
}

/// The variables for one git command run by a program (an IDE), with the token given to
/// git through the environment of that command only. Works without gitsession installed.
pub fn process_env(account: &Account, token: &str) -> Vec<(String, String)> {
    let helper = "!f() { test \"$1\" = get && printf 'username=%s\\npassword=%s\\n' \
                  \"$GITSESSION_USER\" \"$GITSESSION_TOKEN\"; }; f"
        .to_string();
    let mut vars = vec![
        ("GITSESSION_ACCOUNT".to_string(), account.id.clone()),
        ("GITSESSION_USER".to_string(), account.username.clone()),
        ("GITSESSION_TOKEN".to_string(), token.to_string()),
    ];
    vars.extend(config_vars(&config(account, helper)));
    if let Some(ssh) = ssh_command(account) {
        vars.push(("GIT_SSH_COMMAND".to_string(), ssh));
    }
    vars
}

/// A script that sets `vars` in `shell`.
pub fn set_script(vars: &[(String, String)], shell: Shell) -> String {
    let mut out = String::new();
    for (k, v) in vars {
        out.push_str(&match shell {
            Shell::Posix => format!("export {k}={}\n", sh_quote(v)),
            Shell::Fish => format!(
                "set -gx {k} '{}'\n",
                v.replace('\\', "\\\\").replace('\'', "\\'")
            ),
            Shell::PowerShell => format!("$env:{k} = '{}'\n", v.replace('\'', "''")),
        });
    }
    out
}

/// A script that removes what `set_script` set, as listed in `GITSESSION_VARS`.
pub fn unset_script(names: &str, shell: Shell) -> String {
    let mut out = String::new();
    let names = names
        .split_whitespace()
        .filter(|n| n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .chain(["GITSESSION_VARS"]);
    for name in names {
        out.push_str(&match shell {
            Shell::Posix => format!("unset {name}\n"),
            Shell::Fish => format!("set -e {name}\n"),
            Shell::PowerShell => {
                format!("Remove-Item Env:{name} -ErrorAction SilentlyContinue\n")
            }
        });
    }
    out
}

/// The function to put in the shell's startup file, so `gitsession use` and
/// `gitsession off` can change the terminal they run in.
pub fn init_script(exe: &Path, shell: Shell) -> String {
    let exe = exe.to_string_lossy();
    match shell {
        Shell::Posix => format!(
            r#"gitsession() {{
  case "$1" in
    use|off)
      __gitsession_script="$(GITSESSION_WRAPPED=1 {exe} "$@")" || return $?
      eval "$__gitsession_script"
      unset __gitsession_script
      ;;
    *) {exe} "$@" ;;
  esac
}}
"#,
            exe = sh_quote(&exe)
        ),
        Shell::Fish => format!(
            r#"function gitsession
  switch "$argv[1]"
    case use off
      set -l script (env GITSESSION_WRAPPED=1 '{exe}' $argv); or return $status
      printf '%s\n' $script | source
    case '*'
      '{exe}' $argv
  end
end
"#,
            exe = exe.replace('\\', "\\\\").replace('\'', "\\'")
        ),
        Shell::PowerShell => format!(
            r#"function gitsession {{
  if ($args.Count -gt 0 -and ($args[0] -eq 'use' -or $args[0] -eq 'off')) {{
    $env:GITSESSION_WRAPPED = '1'
    $script = & '{exe}' @args
    $code = $LASTEXITCODE
    Remove-Item Env:GITSESSION_WRAPPED -ErrorAction SilentlyContinue
    if ($code -eq 0) {{ Invoke-Expression ($script -join "`n") }}
  }} else {{
    & '{exe}' @args
  }}
}}
"#,
            exe = exe.replace('\'', "''")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alice() -> Account {
        Account {
            id: "alice@github.com".into(),
            host: "github.com".into(),
            username: "alice".into(),
            name: "Alice O'Neil".into(),
            email: "alice@example.com".into(),
            ssh_key: Some("/home/alice/.ssh/id_work".into()),
            added: 0,
        }
    }

    fn get<'a>(vars: &'a [(String, String)], key: &str) -> Option<&'a str> {
        vars.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    #[test]
    fn a_terminal_gets_the_identity_and_a_helper_for_its_host_only() {
        let vars = terminal_env(&alice(), Path::new("/usr/local/bin/gitsession"));
        assert_eq!(get(&vars, "GITSESSION_ACCOUNT"), Some("alice@github.com"));
        assert_eq!(get(&vars, "GIT_CONFIG_COUNT"), Some("5"));
        assert_eq!(
            get(&vars, "GIT_CONFIG_KEY_0"),
            Some("credential.https://github.com.helper")
        );
        assert_eq!(get(&vars, "GIT_CONFIG_VALUE_0"), Some(""));
        assert_eq!(
            get(&vars, "GIT_CONFIG_VALUE_1"),
            Some("!'/usr/local/bin/gitsession' credential --account 'alice@github.com'")
        );
        assert_eq!(get(&vars, "GIT_CONFIG_VALUE_3"), Some("Alice O'Neil"));
        assert_eq!(
            get(&vars, "GIT_SSH_COMMAND"),
            Some("ssh -i '/home/alice/.ssh/id_work' -o IdentitiesOnly=yes")
        );
        assert!(
            vars.iter().all(|(_, v)| !v.contains("ghp_")),
            "the token is not in a terminal's environment"
        );
        let listed = get(&vars, "GITSESSION_VARS").unwrap();
        assert!(listed.contains("GIT_CONFIG_VALUE_4") && listed.contains("GIT_SSH_COMMAND"));
    }

    #[test]
    fn scripts_quote_values_for_each_shell() {
        let vars = vec![("A".to_string(), "it's".to_string())];
        assert_eq!(set_script(&vars, Shell::Posix), "export A='it'\\''s'\n");
        assert_eq!(set_script(&vars, Shell::Fish), "set -gx A 'it\\'s'\n");
        assert_eq!(set_script(&vars, Shell::PowerShell), "$env:A = 'it''s'\n");
        assert_eq!(
            unset_script("A B;rm", Shell::Posix),
            "unset A\nunset GITSESSION_VARS\n",
            "only variable names are unset"
        );
    }

    #[test]
    fn shells_are_known_by_name_or_path() {
        assert_eq!(Shell::parse("/bin/zsh"), Some(Shell::Posix));
        assert_eq!(Shell::parse("/opt/homebrew/bin/fish"), Some(Shell::Fish));
        assert_eq!(Shell::parse("pwsh.exe"), Some(Shell::PowerShell));
        assert_eq!(Shell::parse("tcsh"), None);
    }
}
