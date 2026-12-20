//! What makes a terminal (or a single command) use an account: environment variables.

use crate::Account;
use std::path::Path;
use std::process::Command;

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

    /// The shell the shell function runs in (it says so in `GITSESSION_SHELL`), or else
    /// the user's shell from `$SHELL` (PowerShell on Windows).
    pub fn of_wrapper() -> Self {
        std::env::var("GITSESSION_SHELL")
            .ok()
            .and_then(|s| Self::parse(&s))
            .unwrap_or_else(Self::current)
    }

    /// The name of the user's shell (`zsh`, `bash`...), from `$SHELL`.
    pub fn current_name() -> Option<&'static str> {
        let shell = std::env::var("SHELL").ok()?;
        let base = shell
            .rsplit(['/', '\\'])
            .next()?
            .trim_end_matches(".exe")
            .to_lowercase();
        ["zsh", "bash", "fish", "sh", "pwsh", "powershell"]
            .into_iter()
            .find(|n| *n == base)
    }

    /// The user's shell, from `$SHELL` (PowerShell on Windows).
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

/// What a terminal (or a program) already has before an account is put on it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Before {
    /// How many `GIT_CONFIG_*` entries are the user's own: the account's come after them,
    /// and `off` gives them back.
    pub config_count: usize,
    /// The variables an account set earlier (`GITSESSION_VARS`): cleared before another
    /// account's are set, so nothing of the first (its SSH key, say) is left over.
    pub previous: Vec<String>,
}

impl Before {
    /// What this process's environment has.
    pub fn from_env() -> Self {
        Self::read(|k| std::env::var(k).ok())
    }

    pub fn read(get: impl Fn(&str) -> Option<String>) -> Self {
        let previous = get("GITSESSION_VARS")
            .map(|v| var_names(&v))
            .unwrap_or_default();
        let count = |k: &str| get(k).and_then(|v| v.trim().parse::<usize>().ok());
        // In an account's terminal, GIT_CONFIG_COUNT counts the account's entries too.
        let config_count = if previous.is_empty() {
            count("GIT_CONFIG_COUNT")
        } else {
            count(BASE)
        };
        Self {
            config_count: config_count.unwrap_or(0).min(1000),
            previous,
        }
    }
}

/// Where the user's own `GIT_CONFIG_*` entries end, while an account is on.
const BASE: &str = "GITSESSION_CONFIG_BASE";

/// The variable names in a `GITSESSION_VARS` list (anything else is dropped).
fn var_names(list: &str) -> Vec<String> {
    list.split_whitespace()
        .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .map(str::to_string)
        .collect()
}

/// Takes off `cmd` what an earlier account put in the environment it inherits, giving the
/// user's own `GIT_CONFIG_*` entries back: it then runs with the user's own settings.
pub fn clear_previous(cmd: &mut Command, before: &Before) {
    for name in &before.previous {
        if name == "GIT_CONFIG_COUNT" && before.config_count > 0 {
            cmd.env(name, before.config_count.to_string());
        } else {
            cmd.env_remove(name);
        }
    }
    cmd.env_remove("GITSESSION_VARS");
}

/// `text` quoted for a POSIX shell: inside single quotes.
pub fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// git configuration, as `GIT_CONFIG_*` variables (git 2.31 and later). They come after
/// every configuration file, so they win over them; and after the user's own entries.
fn config_vars(entries: &[(String, String)], before: &Before) -> Vec<(String, String)> {
    let base = before.config_count;
    let mut vars = vec![(
        "GIT_CONFIG_COUNT".to_string(),
        (base + entries.len()).to_string(),
    )];
    for (i, (key, value)) in entries.iter().enumerate() {
        vars.push((format!("GIT_CONFIG_KEY_{}", base + i), key.clone()));
        vars.push((format!("GIT_CONFIG_VALUE_{}", base + i), value.clone()));
    }
    if base > 0 {
        vars.push((BASE.to_string(), base.to_string()));
    }
    vars
}

/// The configuration both kinds of session share: who commits, and who answers for the
/// account's host. The empty helper first clears the helpers set in configuration files
/// (the Keychain's, for one) for that host only: other hosts work as before. Without a
/// helper (an account with only an SSH key), https asks nobody: no other account's token
/// is ever sent for it. With a GPG key, commits and tags are signed with it.
fn config(account: &Account, helper: Option<String>) -> Vec<(String, String)> {
    let scope = format!("credential.https://{}.helper", account.host);
    let mut entries = vec![(scope.clone(), String::new())];
    if let Some(helper) = helper {
        entries.push((scope, helper));
    }
    entries.extend([
        (
            format!("credential.https://{}.username", account.host),
            account.username.clone(),
        ),
        ("user.name".to_string(), account.name.clone()),
        ("user.email".to_string(), account.email.clone()),
    ]);
    if let Some(key) = &account.gpg_key {
        entries.extend([
            ("gpg.format".to_string(), "openpgp".to_string()),
            ("user.signingkey".to_string(), key.clone()),
            ("commit.gpgsign".to_string(), "true".to_string()),
            ("tag.gpgsign".to_string(), "true".to_string()),
        ]);
    }
    entries
}

fn ssh_command(account: &Account) -> Option<String> {
    account
        .ssh_key
        .as_ref()
        .map(|key| format!("ssh -i {} -o IdentitiesOnly=yes", sh_quote(key)))
}

/// The variables that make a terminal use `account`. git asks `exe` (this program) for
/// the token when it needs it, so the token itself is never in the terminal's environment.
/// `before` is what the terminal has already (`Before::from_env()`).
pub fn terminal_env(account: &Account, exe: &Path, before: &Before) -> Vec<(String, String)> {
    let helper = credential_helper(account, exe);
    let mut vars = vec![("GITSESSION_ACCOUNT".to_string(), account.id.clone())];
    vars.extend(config_vars(&config(account, Some(helper)), before));
    if let Some(ssh) = ssh_command(account) {
        vars.push(("GIT_SSH_COMMAND".to_string(), ssh));
    }
    let names: Vec<&str> = vars.iter().map(|(k, _)| k.as_str()).collect();
    let list = names.join(" ");
    vars.push(("GITSESSION_VARS".to_string(), list));
    vars
}

/// git's credential helper for `account`: asks `exe` (this program) for its token.
fn credential_helper(account: &Account, exe: &Path) -> String {
    format!(
        "!{} credential --account {}",
        sh_quote(&exe.to_string_lossy()),
        sh_quote(&account.id)
    )
}

/// The git settings that pin a repository to `account` (`gitsession pin`): the same as a
/// terminal gets, as config entries, plus `gitsession.account` to say which account.
pub fn repo_entries(account: &Account, exe: &Path) -> Vec<(String, String)> {
    let mut entries = config(account, Some(credential_helper(account, exe)));
    if let Some(ssh) = ssh_command(account) {
        entries.push(("core.sshCommand".to_string(), ssh));
    }
    entries.push(("gitsession.account".to_string(), account.id.clone()));
    entries
}

/// The variables for one git command run by a program (an IDE), with the token given to
/// git through the environment of that command only. Works without gitsession installed.
/// Clear what an earlier account left first: [`clear_previous`].
/// `token` is `None` for an account with only an SSH key.
pub fn process_env(
    account: &Account,
    token: Option<&str>,
    before: &Before,
) -> Vec<(String, String)> {
    let helper = "!f() { test \"$1\" = get && printf 'username=%s\\npassword=%s\\n' \
                  \"$GITSESSION_USER\" \"$GITSESSION_TOKEN\"; }; f"
        .to_string();
    let mut vars = vec![("GITSESSION_ACCOUNT".to_string(), account.id.clone())];
    if let Some(token) = token {
        vars.push(("GITSESSION_USER".to_string(), account.username.clone()));
        vars.push(("GITSESSION_TOKEN".to_string(), token.to_string()));
    }
    vars.extend(config_vars(&config(account, token.map(|_| helper)), before));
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

/// A script that removes what an account set (`before.previous`), and gives the user's
/// own `GIT_CONFIG_*` entries back.
pub fn unset_script(before: &Before, shell: Shell) -> String {
    let mut out = String::new();
    let names = before
        .previous
        .iter()
        .map(String::as_str)
        .chain(["GITSESSION_VARS"]);
    for name in names {
        if name == "GIT_CONFIG_COUNT" && before.config_count > 0 {
            let count = [(name.to_string(), before.config_count.to_string())];
            out.push_str(&set_script(&count, shell));
            continue;
        }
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
    use|switch|switch-account|off)
      __gitsession_script="$(GITSESSION_WRAPPED=1 GITSESSION_SHELL=sh {exe} "$@")" || return $?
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
    case use switch switch-account off
      set -l script (env GITSESSION_WRAPPED=1 GITSESSION_SHELL=fish '{exe}' $argv); or return $status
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
  if ($args.Count -gt 0 -and $args[0] -in @('use', 'switch', 'switch-account', 'off')) {{
    $env:GITSESSION_WRAPPED = '1'
    $env:GITSESSION_SHELL = 'powershell'
    $script = & '{exe}' @args
    $code = $LASTEXITCODE
    Remove-Item Env:GITSESSION_WRAPPED -ErrorAction SilentlyContinue
    Remove-Item Env:GITSESSION_SHELL -ErrorAction SilentlyContinue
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

/// The marker on the line `init --install` adds, so it is added once.
pub const INSTALL_MARK: &str = "# gitsession: switch git accounts per terminal";

/// The line that loads the shell function at every shell start. `name` is the shell's
/// own name (`zsh`, `bash`...), for the POSIX ones.
pub fn install_line(exe: &Path, shell: Shell, name: &str) -> String {
    let exe = exe.to_string_lossy();
    match shell {
        Shell::Posix => {
            let name = if matches!(name, "bash" | "zsh") {
                name
            } else {
                "sh"
            };
            format!(
                "eval \"$({} init {name})\" {INSTALL_MARK}\n",
                sh_quote(&exe)
            )
        }
        Shell::Fish => format!(
            "'{}' init fish | source {INSTALL_MARK}\n",
            exe.replace('\\', "\\\\").replace('\'', "\\'")
        ),
        Shell::PowerShell => format!(
            "& '{}' init powershell | Out-String | Invoke-Expression {INSTALL_MARK}\n",
            exe.replace('\'', "''")
        ),
    }
}

/// `file`'s text with `line` added at the end, or `None` when it has it already.
pub fn with_install_line(file: &str, line: &str) -> Option<String> {
    if file.lines().any(|l| l.contains(INSTALL_MARK)) {
        return None;
    }
    let mut out = file.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(line);
    Some(out)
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
            gpg_key: None,
            added: 0,
        }
    }

    fn get<'a>(vars: &'a [(String, String)], key: &str) -> Option<&'a str> {
        vars.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    #[test]
    fn a_terminal_gets_the_identity_and_a_helper_for_its_host_only() {
        let vars = terminal_env(
            &alice(),
            Path::new("/usr/local/bin/gitsession"),
            &Before::default(),
        );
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
        let before = Before::read(|k| (k == "GITSESSION_VARS").then(|| "A B;rm".to_string()));
        assert_eq!(
            unset_script(&before, Shell::Posix),
            "unset A\nunset GITSESSION_VARS\n",
            "only variable names are unset"
        );
    }

    fn env_of(vars: &[(String, String)]) -> impl Fn(&str) -> Option<String> + '_ {
        move |k| get(vars, k).map(str::to_string)
    }

    #[test]
    fn the_users_own_git_config_entries_come_first_and_come_back() {
        // The user's terminal already gives git one setting of its own.
        let own = vec![
            ("GIT_CONFIG_COUNT".to_string(), "1".to_string()),
            ("GIT_CONFIG_KEY_0".to_string(), "core.editor".to_string()),
            ("GIT_CONFIG_VALUE_0".to_string(), "nano".to_string()),
        ];
        let before = Before::read(env_of(&own));
        assert_eq!(
            before,
            Before {
                config_count: 1,
                previous: vec![]
            }
        );
        let vars = terminal_env(&alice(), Path::new("/bin/gitsession"), &before);
        assert_eq!(get(&vars, "GIT_CONFIG_COUNT"), Some("6"));
        assert_eq!(
            get(&vars, "GIT_CONFIG_KEY_1"),
            Some("credential.https://github.com.helper")
        );
        assert_eq!(
            get(&vars, "GIT_CONFIG_KEY_0"),
            None,
            "the user's entry is left alone"
        );

        // In that account's terminal, another account still starts after the user's entry.
        let mut terminal = own.clone();
        terminal.extend(vars.clone());
        let again = Before::read(env_of(&terminal));
        assert_eq!(again.config_count, 1);
        assert!(again.previous.contains(&"GIT_SSH_COMMAND".to_string()));

        // off: the account's variables go, the user's count comes back.
        let off = unset_script(&again, Shell::Posix);
        assert!(off.contains("export GIT_CONFIG_COUNT='1'\n"), "{off}");
        assert!(
            off.contains("unset GIT_CONFIG_KEY_1\n") && !off.contains("GIT_CONFIG_KEY_0"),
            "{off}"
        );
        assert!(off.contains("unset GITSESSION_CONFIG_BASE\n"), "{off}");
    }

    #[test]
    fn a_command_loses_what_an_earlier_account_set() {
        let terminal = terminal_env(&alice(), Path::new("/bin/gitsession"), &Before::default());
        let before = Before::read(env_of(&terminal));
        let mut cmd = Command::new("true");
        clear_previous(&mut cmd, &before);
        let removed: Vec<String> = cmd
            .get_envs()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        for name in [
            "GIT_SSH_COMMAND",
            "GITSESSION_ACCOUNT",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_VALUE_1",
            "GITSESSION_VARS",
        ] {
            assert!(
                removed.contains(&name.to_string()),
                "{name} kept: {removed:?}"
            );
        }
    }

    #[test]
    fn the_shell_function_says_which_shell_it_runs_in() {
        let exe = Path::new("/bin/gitsession");
        assert!(init_script(exe, Shell::Posix).contains("GITSESSION_SHELL=sh "));
        assert!(init_script(exe, Shell::Fish).contains("GITSESSION_SHELL=fish "));
        assert!(
            init_script(exe, Shell::PowerShell).contains("$env:GITSESSION_SHELL = 'powershell'")
        );
    }

    #[test]
    fn an_account_with_a_gpg_key_signs_and_one_without_a_token_sends_none() {
        let mut a = alice();
        a.gpg_key = Some("ABCDEF0123456789".into());
        let vars = process_env(&a, None, &Before::default());
        let entries: Vec<(&str, &str)> =
            (0..get(&vars, "GIT_CONFIG_COUNT").unwrap().parse().unwrap())
                .map(|i| {
                    (
                        get(&vars, &format!("GIT_CONFIG_KEY_{i}")).unwrap(),
                        get(&vars, &format!("GIT_CONFIG_VALUE_{i}")).unwrap(),
                    )
                })
                .collect();
        assert!(entries.contains(&("user.signingkey", "ABCDEF0123456789")));
        assert!(entries.contains(&("commit.gpgsign", "true")));
        // No token: only the reset, so https asks no other account's helper.
        let helpers: Vec<&str> = entries
            .iter()
            .filter(|(k, _)| *k == "credential.https://github.com.helper")
            .map(|(_, v)| *v)
            .collect();
        assert_eq!(helpers, [""]);
        assert_eq!(get(&vars, "GITSESSION_TOKEN"), None);
    }

    #[test]
    fn the_shell_function_handles_switch_account() {
        let exe = Path::new("/bin/gitsession");
        assert!(init_script(exe, Shell::Posix).contains("use|switch|switch-account|off)"));
        assert!(init_script(exe, Shell::Fish).contains("case use switch switch-account off"));
        assert!(init_script(exe, Shell::PowerShell).contains("'switch-account'"));
    }

    #[test]
    fn the_startup_line_is_added_once() {
        let zsh = install_line(Path::new("/opt/bin/gitsession"), Shell::Posix, "zsh");
        assert_eq!(
            zsh,
            format!("eval \"$('/opt/bin/gitsession' init zsh)\" {INSTALL_MARK}\n")
        );
        let line = install_line(Path::new("/opt/bin/gitsession"), Shell::Fish, "fish");
        assert_eq!(
            line,
            format!("'/opt/bin/gitsession' init fish | source {INSTALL_MARK}\n")
        );
        let once = with_install_line("alias ll='ls -l'", &line).unwrap();
        assert_eq!(once, format!("alias ll='ls -l'\n{line}"));
        assert_eq!(with_install_line(&once, &line), None);
        assert_eq!(with_install_line("", &line).unwrap(), line);
    }

    #[test]
    fn shells_are_known_by_name_or_path() {
        assert_eq!(Shell::parse("/bin/zsh"), Some(Shell::Posix));
        assert_eq!(Shell::parse("/opt/homebrew/bin/fish"), Some(Shell::Fish));
        assert_eq!(Shell::parse("pwsh.exe"), Some(Shell::PowerShell));
        assert_eq!(Shell::parse("tcsh"), None);
    }
}
