//! `gitsession help`: every command, its arguments and how to use it, on one page.
//!
//! The commands and arguments are read from the command line definition itself, so the
//! page can't fall behind it; only the examples are written here.

use clap::{Arg, Command};

/// Examples for each command, by its name.
const EXAMPLES: &[(&str, &[(&str, &str)])] = &[
    (
        "login",
        &[
            (
                "gitsession login",
                "sign in in your browser (GitHub, GitLab)",
            ),
            (
                "gitsession login --as work",
                "another account, named \"work\"",
            ),
            ("gitsession login token", "paste a personal access token"),
            (
                "gitsession login ssh-key --as work",
                "make an SSH key and add it to the account",
            ),
            (
                "gitsession login gpg-key",
                "make a GPG key that signs the account's commits",
            ),
            (
                "echo \"$TOKEN\" | gitsession login --with-token --user alice",
                "from a script",
            ),
        ],
    ),
    (
        "logout",
        &[
            (
                "gitsession logout work",
                "sign out the account named in `list active-accounts`",
            ),
            ("gitsession logout --all", "sign out every account"),
        ],
    ),
    (
        "list",
        &[
            (
                "gitsession list active-accounts",
                "the accounts ready to switch to",
            ),
            (
                "gitsession list",
                "every account, also those whose token is gone",
            ),
            ("gitsession list --json", "for scripts"),
        ],
    ),
    (
        "use",
        &[
            (
                "gitsession switch-account work",
                "this terminal now commits and pushes as work",
            ),
            (
                "gitsession use alice@github.com",
                "the same, by its full name",
            ),
        ],
    ),
    ("off", &[("gitsession off", "back to git's own settings")]),
    (
        "check",
        &[
            ("gitsession check", "every account: token, SSH key, GPG key"),
            ("gitsession check work", "one account"),
        ],
    ),
    (
        "token",
        &[(
            "GH_TOKEN=$(gitsession token work) gh pr list",
            "give the token to another tool",
        )],
    ),
    (
        "orgs",
        &[(
            "gitsession orgs work",
            "the organizations the account can reach, and each one's repo count",
        )],
    ),
    (
        "repos",
        &[
            (
                "gitsession repos work",
                "every repository, with URLs to clone",
            ),
            (
                "gitsession repos work --org acme",
                "only the repositories in one organization or group",
            ),
        ],
    ),
    (
        "log",
        &[
            (
                "gitsession log work acme/site",
                "the latest commits on the default branch",
            ),
            (
                "gitsession log work acme/site --branch dev --limit 50",
                "50 commits from another branch",
            ),
        ],
    ),
    (
        "edit",
        &[
            (
                "gitsession edit work --email bob@company.com",
                "commits use another email",
            ),
            (
                "gitsession edit work --ssh-key ~/.ssh/id_work",
                "use an SSH key you have",
            ),
            ("gitsession edit work --no-gpg-key", "stop signing commits"),
        ],
    ),
    (
        "rename",
        &[(
            "gitsession rename bob@github.com work",
            "call the account \"work\"",
        )],
    ),
    (
        "pin",
        &[(
            "cd ~/code/company-app && gitsession pin work",
            "this repository always uses work",
        )],
    ),
    (
        "unpin",
        &[(
            "gitsession unpin",
            "this repository uses git's own settings again",
        )],
    ),
    (
        "completions",
        &[
            (
                "gitsession completions zsh > ~/.zfunc/_gitsession",
                "zsh (~/.zfunc in fpath)",
            ),
            (
                "gitsession completions bash > ~/.gitsession.bash",
                "bash: source it in ~/.bashrc",
            ),
            (
                "gitsession completions fish > ~/.config/fish/completions/gitsession.fish",
                "fish",
            ),
        ],
    ),
    (
        "status",
        &[("gitsession status", "which account this terminal uses")],
    ),
    (
        "env",
        &[
            (
                "eval \"$(gitsession env work)\"",
                "use an account without the shell function",
            ),
            (
                "gitsession env work --shell fish | source",
                "the same in fish",
            ),
        ],
    ),
    (
        "shell",
        &[(
            "gitsession shell work",
            "a new shell as work; exit to come back",
        )],
    ),
    (
        "exec",
        &[("gitsession exec work -- git push", "one command as work")],
    ),
    (
        "init",
        &[
            (
                "gitsession init --install",
                "once: every new terminal can switch accounts",
            ),
            ("eval \"$(gitsession init zsh)\"", "this terminal only"),
        ],
    ),
    (
        "help",
        &[
            ("gitsession help", "this page"),
            ("gitsession help login", "one command in full"),
        ],
    ),
];

/// The page `gitsession help` shows.
pub fn guide(cli: &Command) -> String {
    let mut cli = cli.clone();
    cli.build();
    let mut out = String::new();
    if let Some(about) = cli.get_about() {
        out += &format!("{about}\n\n");
    }
    out += "Usage: gitsession <command> [arguments]\n\n\
            An <account> is a name from the first column of `gitsession list active-accounts`\n\
            (such as alice@github.com or work), or just the user name when only one account has it.\n";
    for sub in cli.get_subcommands().filter(|s| !s.is_hide_set()) {
        out += &section(sub);
    }
    out += "\nMore on one command: gitsession help <command>   (or gitsession <command> --help)\n";
    out
}

/// One command: its usage, what it does, its arguments and examples.
fn section(sub: &Command) -> String {
    let name = sub.get_name();
    let mut out = format!("\n{}\n", "─".repeat(72));
    let mut title = format!("gitsession {name}");
    let aliases: Vec<&str> = sub.get_visible_aliases().collect();
    if !aliases.is_empty() {
        title += &format!("   (also: {})", aliases.join(", "));
    }
    out += &format!("{title}\n");
    if let Some(about) = sub.get_long_about().or(sub.get_about()) {
        for line in about.to_string().lines() {
            out += &format!("  {line}\n");
        }
    }
    out += &format!(
        "\n  {}\n",
        sub.clone()
            .render_usage()
            .to_string()
            .trim_start_matches("Usage: ")
    );
    let args: Vec<&Arg> = sub
        .get_arguments()
        .filter(|a| !a.is_hide_set() && !matches!(a.get_id().as_str(), "help" | "version"))
        .collect();
    if !args.is_empty() {
        out += "\n  Arguments:\n";
        let rows: Vec<(String, String)> = args.iter().map(|a| (arg_name(a), arg_help(a))).collect();
        let width = rows
            .iter()
            .map(|(n, _)| n.chars().count())
            .max()
            .unwrap_or(0);
        for (n, h) in rows {
            let mut lines = h.lines();
            out += &format!("    {n:width$}  {}\n", lines.next().unwrap_or(""));
            for more in lines {
                out += &format!("    {:width$}  {more}\n", "");
            }
        }
    }
    if let Some((_, examples)) = EXAMPLES.iter().find(|(n, _)| *n == name) {
        out += "\n  Examples:\n";
        let width = examples.iter().map(|(c, _)| c.len()).max().unwrap_or(0);
        for (command, what) in *examples {
            out += &format!("    {command:width$}   # {what}\n");
        }
    }
    out
}

/// `<account>`, `--shell <SHELL>`, `--all`, `[method]`...
fn arg_name(a: &Arg) -> String {
    let value = a
        .get_value_names()
        .and_then(|v| v.first())
        .map(|v| v.to_string())
        .unwrap_or_else(|| a.get_id().to_string().to_uppercase());
    if a.is_positional() {
        let v = value.to_lowercase();
        let v = if a.get_num_args().is_some_and(|n| n.max_values() > 1) {
            format!("{v}...")
        } else {
            v
        };
        return if a.is_required_set() {
            format!("<{v}>")
        } else {
            format!("[{v}]")
        };
    }
    let flag = match (a.get_short(), a.get_long()) {
        (Some(s), Some(l)) => format!("-{s}, --{l}"),
        (None, Some(l)) => format!("--{l}"),
        (Some(s), None) => format!("-{s}"),
        (None, None) => a.get_id().to_string(),
    };
    if a.get_action().takes_values() {
        format!("{flag} <{value}>")
    } else {
        flag
    }
}

/// What an argument does, with the values it takes and its default.
fn arg_help(a: &Arg) -> String {
    let mut text = a
        .get_long_help()
        .or(a.get_help())
        .map(|h| h.to_string())
        .unwrap_or_default();
    let possible: Vec<_> = a
        .get_possible_values()
        .into_iter()
        .filter(|v| !v.is_hide_set())
        .collect();
    // The values of a choice (login's method, list's which), one a line, when they say
    // what they do: bare names (completions' shells) are already in the help text.
    if a.is_positional() && possible.iter().any(|v| v.get_help().is_some()) {
        let width = possible
            .iter()
            .map(|v| v.get_name().len())
            .max()
            .unwrap_or(0);
        for v in &possible {
            let h = v.get_help().map(|h| h.to_string()).unwrap_or_default();
            text += &format!("\n  {:width$}  {h}", v.get_name());
        }
    }
    let defaults: Vec<String> = a
        .get_default_values()
        .iter()
        .map(|v| v.to_string_lossy().into_owned())
        .collect();
    // A plain flag's default ("false") says nothing.
    if !defaults.is_empty() && a.get_action().takes_values() {
        text += &format!(" [default: {}]", defaults.join(", "));
    }
    text
}

/// The full help of one command (or one of its aliases), as `<command> --help` shows it.
pub fn of_command(cli: &Command, name: &str) -> Result<String, String> {
    let mut cli = cli.clone();
    cli.build();
    let Some(sub) = cli.get_subcommands_mut().find(|s| {
        !s.is_hide_set() && (s.get_name() == name || s.get_all_aliases().any(|a| a == name))
    }) else {
        let names: Vec<&str> = cli
            .get_subcommands()
            .filter(|s| !s.is_hide_set())
            .map(|s| s.get_name())
            .collect();
        return Err(format!(
            "There is no command \"{name}\". The commands: {}.",
            names.join(", ")
        ));
    };
    let mut out = sub.render_long_help().to_string();
    let wanted = sub.get_name().to_string();
    if let Some((_, examples)) = EXAMPLES.iter().find(|(n, _)| *n == wanted) {
        out += "\nExamples:\n";
        let width = examples.iter().map(|(c, _)| c.len()).max().unwrap_or(0);
        for (command, what) in *examples {
            out += &format!("  {command:width$}   # {what}\n");
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_examples() {
        let cli = crate::cli();
        for sub in cli.get_subcommands().filter(|s| !s.is_hide_set()) {
            assert!(
                EXAMPLES.iter().any(|(n, _)| *n == sub.get_name()),
                "no examples for gitsession {}",
                sub.get_name()
            );
        }
        for (name, _) in EXAMPLES {
            assert!(
                cli.get_subcommands().any(|s| s.get_name() == *name),
                "examples for a command that doesn't exist: {name}"
            );
        }
    }

    #[test]
    fn the_guide_shows_every_command_and_its_arguments() {
        let page = guide(&crate::cli());
        for needle in [
            "gitsession login",
            "[method]",
            "browser",
            "ssh-key",
            "gpg-key",
            "--no-passphrase",
            "gitsession logout",
            "--all",
            "gitsession list",
            "active-accounts",
            "switch-account",
            "gitsession exec",
            "--install",
            "gitsession help",
        ] {
            assert!(page.contains(needle), "{needle} missing from:\n{page}");
        }
        assert!(
            !page.contains("credential"),
            "the hidden command is not shown"
        );
        // The section of `completions`, up to its examples.
        let completions = page
            .split('─')
            .find(|s| s.trim_start().starts_with("gitsession completions"))
            .unwrap();
        let completions = completions.split("Examples:").next().unwrap();
        assert_eq!(
            completions.matches("elvish").count(),
            1,
            "values without a description aren't listed again:\n{completions}"
        );
    }

    #[test]
    fn help_of_one_command_by_name_or_alias() {
        let cli = crate::cli();
        let login = of_command(&cli, "login").unwrap();
        assert!(
            login.contains("--client-id") && login.contains("Examples:"),
            "{login}"
        );
        let switch = of_command(&cli, "switch-account").unwrap();
        assert!(
            switch.contains("gitsession switch-account work"),
            "{switch}"
        );
        let err = of_command(&cli, "nope").unwrap_err();
        assert!(err.contains("login") && err.contains("logout"), "{err}");
    }
}
