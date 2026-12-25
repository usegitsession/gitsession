//! `gitsession`: sign in several git accounts on one computer, and pick one per terminal.

mod browse;
mod help;
mod login;
mod manage;

use clap::{CommandFactory, Parser, Subcommand};
use gitsession::session::{self, Before, Shell};
use gitsession::{Account, Store, credential, tokens};
use std::io::{IsTerminal, Read};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "gitsession",
    version,
    disable_help_subcommand = true,
    about = "Several git accounts on one computer, one per terminal, all signed in at once.",
    after_help = "Start with:\n  \
                  gitsession login                           sign in an account (kept after a restart)\n  \
                  gitsession init --install                  once: every new terminal can switch accounts\n  \
                  gitsession list active-accounts            the accounts signed in\n  \
                  gitsession switch-account <account>        this terminal now pushes and commits as <account>\n  \
                  gitsession help                            every command, its arguments and examples"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

/// The command line definition, for `gitsession help`.
fn cli() -> clap::Command {
    Cli::command()
}

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Which {
    /// The accounts that can still be used: a token saved, or an SSH or GPG key.
    ActiveAccounts,
}

#[derive(Subcommand)]
enum Command {
    /// Sign in an account: with a token (default), in the browser, or with a new SSH or
    /// GPG key. Accounts signed in before stay signed in.
    Login(login::LoginArgs),
    /// Sign an account out and delete its token; the other accounts stay signed in.
    #[command(visible_alias = "signout")]
    Logout {
        /// The account, as `gitsession list active-accounts` names it.
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        account: Option<String>,
        /// Sign out every account.
        #[arg(long)]
        all: bool,
    },
    /// The accounts signed in (* marks the one this terminal uses).
    /// `list active-accounts`: only those still usable (token, SSH or GPG key), ready to switch to.
    #[command(visible_alias = "ls")]
    List {
        /// `active-accounts`: only the accounts ready to switch to.
        #[arg(value_enum)]
        which: Option<Which>,
        /// Print the accounts as JSON, for scripts.
        #[arg(long)]
        json: bool,
    },
    /// Make this terminal use an account (needs the shell function: gitsession init --install).
    #[command(visible_aliases = ["switch", "switch-account"])]
    Use {
        /// The account, as `gitsession list active-accounts` names it.
        account: String,
    },
    /// Stop using an account in this terminal.
    Off,
    /// The account this terminal uses.
    #[command(visible_alias = "whoami")]
    Status,
    /// Check that each account still works: its token with the host, its SSH key, its GPG key.
    #[command(visible_alias = "doctor")]
    Check {
        /// The account to check (default: every account).
        account: Option<String>,
    },
    /// Print an account's token, for scripts and other tools.
    Token {
        /// The account, as `gitsession list active-accounts` names it.
        account: String,
    },
    /// List the organizations (GitHub) or groups (GitLab) an account can reach, each with
    /// how many repositories in it the account can see.
    Orgs {
        /// The account, as `gitsession list active-accounts` names it.
        account: String,
    },
    /// List the repositories an account can clone, with the https and ssh URLs for each.
    Repos {
        /// The account, as `gitsession list active-accounts` names it.
        account: String,
        /// Only repositories in this organization (GitHub) or group path (GitLab).
        #[arg(long)]
        org: Option<String>,
    },
    /// Show a repository's latest commits on a branch.
    Log {
        /// The account, as `gitsession list active-accounts` names it.
        account: String,
        /// The repository: `owner/name` on GitHub, the full project path on GitLab.
        repo: String,
        /// The branch (default: the repository's default branch).
        #[arg(long)]
        branch: Option<String>,
        /// How many commits to show (1–100).
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Change an account's details: the name and email its commits use, its SSH or GPG key.
    Edit {
        /// The account, as `gitsession list active-accounts` names it.
        account: String,
        /// The name commits are signed with.
        #[arg(long)]
        name: Option<String>,
        /// The email commits are signed with.
        #[arg(long)]
        email: Option<String>,
        /// The user name on the host.
        #[arg(long)]
        user: Option<String>,
        /// A private key for SSH remotes.
        #[arg(long, conflicts_with = "no_ssh_key")]
        ssh_key: Option<PathBuf>,
        /// Stop using an SSH key (the key file stays).
        #[arg(long)]
        no_ssh_key: bool,
        /// The fingerprint of a GPG key in your keyring to sign commits with.
        #[arg(long, conflicts_with = "no_gpg_key")]
        gpg_key: Option<String>,
        /// Stop signing commits (the key stays in your keyring).
        #[arg(long)]
        no_gpg_key: bool,
    },
    /// Give an account a new name; its token and keys go with it.
    #[command(visible_alias = "mv")]
    Rename {
        /// The account, as `gitsession list active-accounts` names it.
        account: String,
        /// Its new name.
        new_name: String,
    },
    /// Make the repository you're in always use an account, in every terminal.
    Pin {
        /// The account, as `gitsession list active-accounts` names it.
        account: String,
    },
    /// The repository you're in uses git's own settings again.
    Unpin,
    /// Print the variables that make a terminal use an account: eval "$(gitsession env alice)".
    Env {
        /// The account, as `gitsession list active-accounts` names it.
        account: String,
        /// sh, bash, zsh, fish or powershell (default: this terminal's).
        #[arg(long)]
        shell: Option<String>,
    },
    /// Open a new shell that uses an account; exit it to go back.
    Shell {
        /// The account, as `gitsession list active-accounts` names it.
        account: String,
    },
    /// Run one command as an account: gitsession exec alice -- git push
    Exec {
        /// The account, as `gitsession list active-accounts` names it.
        account: String,
        /// The command to run and its arguments, after --.
        #[arg(trailing_var_arg = true, required = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Print the shell function to add to your shell's startup file.
    Init {
        /// sh, bash, zsh, fish or powershell (default: this terminal's).
        shell: Option<String>,
        /// Add it to the shell's startup file (once), so every new terminal has it.
        #[arg(long)]
        install: bool,
    },
    /// Print tab completion for a shell: gitsession completions zsh > ~/.zfunc/_gitsession
    Completions {
        /// bash, zsh, fish, powershell or elvish.
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
    /// Every command, its arguments and examples; or one command in full.
    Help {
        /// The command to show in full.
        command: Option<String>,
    },
    /// git's credential helper (git runs this; you don't need to).
    #[command(hide = true)]
    Credential {
        action: String,
        #[arg(long)]
        account: String,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let Some(command) = cli.command else {
        print!("{}", help::guide(&self::cli()));
        return ExitCode::SUCCESS;
    };
    match run(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("gitsession: {e}");
            ExitCode::FAILURE
        }
    }
}

fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("gitsession"))
}

fn shell_named(name: Option<&str>) -> Result<Shell, String> {
    match name {
        None => Ok(Shell::current()),
        Some(n) => Shell::parse(n).ok_or_else(|| {
            format!(
                "gitsession doesn't know the shell \"{n}\": use sh, bash, zsh, fish or powershell."
            )
        }),
    }
}

fn run(command: Command) -> Result<(), String> {
    match command {
        Command::Login(args) => login::run(args),
        Command::Logout { account, all } => {
            let store = Store::open();
            let gone: Vec<Account> = if all {
                if let Some(problem) = store.problem() {
                    return Err(problem.to_string());
                }
                store.accounts.clone()
            } else {
                let account = account.ok_or("Name the account to sign out (see gitsession list active-accounts), or give --all.")?;
                vec![store.find(&account)?.clone()]
            };
            if gone.is_empty() {
                eprintln!("No account is signed in.");
                return Ok(());
            }
            // The accounts first: if that fails, their tokens are still there to sign in with.
            Store::update(store.dir(), |s| {
                for a in &gone {
                    s.remove(&a.id);
                }
                Ok(())
            })?;
            let here = std::env::var("GITSESSION_ACCOUNT").unwrap_or_default();
            for a in &gone {
                tokens::delete(store.dir(), &a.id)?;
                signed_out(a, &here);
            }
            if !all {
                eprintln!("Every other account stays signed in.");
            }
            Ok(())
        }
        Command::Check { account } => manage::check(account.as_deref()),
        Command::Token { account } => manage::token(&account),
        Command::Orgs { account } => browse::orgs(&account),
        Command::Repos { account, org } => browse::repos(&account, org.as_deref()),
        Command::Log {
            account,
            repo,
            branch,
            limit,
        } => browse::log(&account, &repo, branch.as_deref(), limit),
        Command::Edit {
            account,
            name,
            email,
            user,
            ssh_key,
            no_ssh_key,
            gpg_key,
            no_gpg_key,
        } => manage::edit(
            &account,
            manage::Changes {
                name,
                email,
                user,
                ssh_key: if no_ssh_key {
                    Some(None)
                } else {
                    ssh_key.map(Some)
                },
                gpg_key: if no_gpg_key {
                    Some(None)
                } else {
                    gpg_key.map(Some)
                },
            },
        ),
        Command::Rename { account, new_name } => manage::rename(&account, &new_name),
        Command::Pin { account } => manage::pin(&account, &exe()),
        Command::Unpin => manage::unpin(),
        Command::Completions { shell } => {
            clap_complete::generate(shell, &mut cli(), "gitsession", &mut std::io::stdout());
            Ok(())
        }
        Command::Help { command } => {
            match command {
                None => print!("{}", help::guide(&cli())),
                Some(name) => print!("{}", help::of_command(&cli(), &name)?),
            }
            Ok(())
        }
        Command::List { which, json } => {
            let store = Store::open();
            if let Some(problem) = store.problem() {
                return Err(problem.to_string());
            }
            let active_only = which == Some(Which::ActiveAccounts);
            // An account is active when it can still be used: a token saved, or an SSH key
            // or GPG key it was signed in with.
            let accounts: Vec<(&Account, Vec<&str>)> = store
                .accounts
                .iter()
                .map(|a| (a, ways(store.dir(), a)))
                .filter(|(_, ways)| !ways.is_empty() || !active_only)
                .collect();
            if json {
                let list: Vec<&Account> = accounts.iter().map(|(a, _)| *a).collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?
                );
                return Ok(());
            }
            if accounts.is_empty() {
                eprintln!("No account is signed in. Add one: gitsession login");
                return Ok(());
            }
            let here = std::env::var("GITSESSION_ACCOUNT").unwrap_or_default();
            let width = accounts.iter().map(|(a, _)| a.id.len()).max().unwrap_or(0);
            for (a, ways) in &accounts {
                let mark = if a.id == here { "*" } else { " " };
                let how = if ways.is_empty() {
                    "  (token gone: sign in again)".to_string()
                } else {
                    format!("  [{}]", ways.join(", "))
                };
                println!(
                    "{mark} {:width$}  {} on {}  <{}>{how}",
                    a.id, a.username, a.host, a.email
                );
            }
            if active_only && std::io::stdout().is_terminal() {
                eprintln!("\nSwitch this terminal to one: gitsession switch-account <account>");
            }
            Ok(())
        }
        Command::Use { account } => {
            let store = Store::open();
            let account = store.find(&account)?;
            let shell = Shell::of_wrapper();
            let before = Before::from_env();
            let script =
                session::set_script(&session::terminal_env(account, &exe(), &before), shell);
            if std::env::var_os("GITSESSION_WRAPPED").is_none() {
                return Err(format!(
                    "a program can't change the terminal it runs in, so switching needs the \
                     shell function. Add it to your shell's startup file once:\n\n  \
                     gitsession init --install\n\nthen open a new terminal. Or, for this terminal \
                     only:\n\n  eval \"$(gitsession env {})\"",
                    account.id
                ));
            }
            // Clear the previous account's variables first (its SSH key, say).
            if !before.previous.is_empty() {
                print!("{}", session::unset_script(&before, shell));
            }
            print!("{script}");
            eprintln!(
                "This terminal now uses {}: commits as {} <{}>, signs in to {} as {}.",
                account.id, account.name, account.email, account.host, account.username
            );
            Ok(())
        }
        Command::Off => {
            if std::env::var_os("GITSESSION_WRAPPED").is_none() {
                return Err(
                    "`off` needs the shell function. Add it once with gitsession init --install, \
                     then open a new terminal."
                        .into(),
                );
            }
            let before = Before::from_env();
            if before.previous.is_empty() {
                eprintln!("This terminal wasn't using an account.");
            } else {
                print!("{}", session::unset_script(&before, Shell::of_wrapper()));
                eprintln!("This terminal uses git's own settings again.");
            }
            Ok(())
        }
        Command::Status => {
            let pinned = std::env::current_dir()
                .ok()
                .and_then(|d| manage::pinned(&d));
            let Ok(id) = std::env::var("GITSESSION_ACCOUNT") else {
                match pinned {
                    Some(p) => println!(
                        "{p} (this repository is pinned to it: gitsession unpin undoes that)"
                    ),
                    None => {
                        eprintln!("This terminal uses git's own settings (no gitsession account).")
                    }
                }
                return Ok(());
            };
            if let Some(p) = pinned.filter(|p| *p != id) {
                eprintln!("(This repository is pinned to {p}, but this terminal uses {id}.)");
            }
            let store = Store::open();
            if let Some(problem) = store.problem() {
                return Err(problem.to_string());
            }
            match store.find(&id) {
                Ok(a) => println!(
                    "{}: commits as {} <{}>, signs in to {} as {}{}",
                    a.id,
                    a.name,
                    a.email,
                    a.host,
                    a.username,
                    a.ssh_key
                        .as_ref()
                        .map(|k| format!(", SSH key {k}"))
                        .unwrap_or_default()
                        + &a.gpg_key
                            .as_ref()
                            .map(|k| format!(", signs commits with GPG key {k}"))
                            .unwrap_or_default()
                ),
                Err(_) => println!("{id} (signed out since: run gitsession off)"),
            }
            Ok(())
        }
        Command::Env { account, shell } => {
            let store = Store::open();
            let account = store.find(&account)?;
            let shell = shell_named(shell.as_deref())?;
            let before = Before::from_env();
            if !before.previous.is_empty() {
                print!("{}", session::unset_script(&before, shell));
            }
            print!(
                "{}",
                session::set_script(&session::terminal_env(account, &exe(), &before), shell)
            );
            Ok(())
        }
        Command::Shell { account } => {
            let store = Store::open();
            let account = store.find(&account)?;
            let program = std::env::var("SHELL").unwrap_or_else(|_| {
                if cfg!(windows) {
                    "powershell".into()
                } else {
                    "/bin/sh".into()
                }
            });
            eprintln!(
                "A shell for {} (commits as {} <{}>). Type exit to leave it.",
                account.id, account.name, account.email
            );
            let status = as_account(std::process::Command::new(&program), account)
                .status()
                .map_err(|e| format!("Could not start {program}: {e}"))?;
            eprintln!("Back to this terminal's own account.");
            exit_with(status)
        }
        Command::Exec { account, command } => {
            let store = Store::open();
            let account = store.find(&account)?;
            let (program, args) = command.split_first().ok_or("Nothing to run.")?;
            let mut cmd = std::process::Command::new(program);
            cmd.args(args);
            let status = as_account(cmd, account)
                .status()
                .map_err(|e| format!("Could not run {program}: {e}"))?;
            exit_with(status)
        }
        Command::Init {
            shell: named,
            install,
        } => {
            let shell = shell_named(named.as_deref())?;
            if install {
                // The shell's own name: the one given, or the terminal's.
                let name = named
                    .as_deref()
                    .map(|n| {
                        n.rsplit(['/', '\\'])
                            .next()
                            .unwrap_or(n)
                            .trim_end_matches(".exe")
                            .to_lowercase()
                    })
                    .or_else(|| Shell::current_name().map(str::to_string))
                    .unwrap_or_else(|| "sh".into());
                return install_function(shell, &name);
            }
            print!("{}", session::init_script(&exe(), shell));
            Ok(())
        }
        Command::Credential { action, account } => {
            // Only `get`: git's `store` and `erase` must not change a gitsession token.
            if action != "get" {
                let _ = std::io::stdin().read_to_end(&mut Vec::new());
                return Ok(());
            }
            let mut input = String::new();
            let _ = std::io::stdin().read_to_string(&mut input);
            let request = credential::parse(&input);
            let store = Store::open();
            let Ok(account) = store.find(&account) else {
                return Ok(());
            };
            if !credential::is_for(&request, account) {
                return Ok(());
            }
            let token = tokens::load(store.dir(), &account.id)?;
            print!("{}", credential::answer(account, &token));
            Ok(())
        }
    }
}

/// What signing `a` out leaves behind: its keys are the user's and may be in use elsewhere.
fn signed_out(a: &Account, here: &str) {
    eprintln!("Signed out {}.", a.id);
    if let Some(key) = &a.ssh_key {
        eprintln!(
            "  Its SSH key stays at {key}: remove it from the account's settings and delete it if it isn't needed."
        );
    }
    if let Some(fpr) = &a.gpg_key {
        eprintln!(
            "  Its GPG key {fpr} stays in your keyring: gpg --delete-secret-and-public-key {fpr} removes it."
        );
    }
    if a.id == here {
        eprintln!("  This terminal still points at it: run gitsession off.");
    }
}

/// How `account` can be used: its token, SSH key and GPG key, those still there.
fn ways(dir: &std::path::Path, account: &Account) -> Vec<&'static str> {
    let mut ways = Vec::new();
    if tokens::exists(dir, &account.id) {
        ways.push("token");
    }
    if account
        .ssh_key
        .as_ref()
        .is_some_and(|k| std::path::Path::new(k).exists())
    {
        ways.push("ssh key");
    }
    if account.gpg_key.is_some() {
        ways.push("gpg key");
    }
    ways
}

/// `cmd` set up for `account`, without anything an account this terminal used left over.
fn as_account(mut cmd: std::process::Command, account: &Account) -> std::process::Command {
    let before = Before::from_env();
    session::clear_previous(&mut cmd, &before);
    cmd.envs(session::terminal_env(account, &exe(), &before));
    cmd
}

/// The startup file `shell` reads in every new terminal. `GITSESSION_STARTUP_FILE` names
/// another (the Windows installer gives PowerShell's own `$PROFILE`, which differs
/// between Windows PowerShell 5.1 and PowerShell 7).
fn startup_file(shell: Shell, name: &str) -> Result<PathBuf, String> {
    if let Some(file) = std::env::var_os("GITSESSION_STARTUP_FILE").filter(|f| !f.is_empty()) {
        return Ok(PathBuf::from(file));
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or("No home folder (HOME) to find the shell's startup file in.")?;
    Ok(match shell {
        Shell::Fish => home.join(".config/fish/config.fish"),
        Shell::PowerShell => {
            if cfg!(windows) {
                home.join("Documents/PowerShell/Microsoft.PowerShell_profile.ps1")
            } else {
                home.join(".config/powershell/Microsoft.PowerShell_profile.ps1")
            }
        }
        Shell::Posix => match name {
            "zsh" => std::env::var_os("ZDOTDIR")
                .map(PathBuf::from)
                .unwrap_or(home)
                .join(".zshrc"),
            // macOS terminals start bash as a login shell, which reads ~/.bash_profile.
            "bash" if cfg!(target_os = "macos") => home.join(".bash_profile"),
            "bash" => home.join(".bashrc"),
            _ => home.join(".profile"),
        },
    })
}

/// Adds the line that loads the shell function to the shell's startup file, once.
fn install_function(shell: Shell, name: &str) -> Result<(), String> {
    let file = startup_file(shell, name)?;
    let old = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("Could not read {}: {e}", file.display())),
    };
    let Some(new) = session::with_install_line(&old, &session::install_line(&exe(), shell, name))
    else {
        eprintln!("{} loads gitsession already.", file.display());
        return Ok(());
    };
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    }
    std::fs::write(&file, new).map_err(|e| format!("Could not write {}: {e}", file.display()))?;
    eprintln!(
        "Added gitsession to {}. Every new terminal can now run:\n  \
         gitsession list active-accounts\n  gitsession switch-account <account>\n\
         (In this terminal, run it once yourself: source {})",
        file.display(),
        file.display()
    );
    Ok(())
}

fn exit_with(status: std::process::ExitStatus) -> Result<(), String> {
    if status.success() {
        Ok(())
    } else {
        std::process::exit(status.code().unwrap_or(1))
    }
}
