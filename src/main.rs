//! `gitsession`: sign in several git accounts on one computer, and pick one per terminal.

use clap::{Parser, Subcommand};
use gitsession::account::{normalize_host, unix_now};
use gitsession::session::{self, Shell};
use gitsession::{Account, Store, credential, tokens, verify};
use std::io::{BufRead, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "gitsession",
    version,
    about = "Several git accounts on one computer, one per terminal, all signed in at once.",
    after_help = "Start with:\n  gitsession login                  sign in an account\n  \
                  eval \"$(gitsession init zsh)\"    in ~/.zshrc (or bash, fish, powershell)\n  \
                  gitsession use <account>          this terminal now pushes and commits as <account>"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Sign in an account with a personal access token.
    Login {
        /// The git host.
        #[arg(long, default_value = "github.com")]
        host: String,
        /// Your user name on the host (read from the token on GitHub and GitLab).
        #[arg(long)]
        user: Option<String>,
        /// A short name for the account (default: user@host).
        #[arg(long = "as")]
        alias: Option<String>,
        /// The name commits are signed with.
        #[arg(long)]
        name: Option<String>,
        /// The email commits are signed with.
        #[arg(long)]
        email: Option<String>,
        /// A private key for SSH remotes, used only with this account.
        #[arg(long)]
        ssh_key: Option<PathBuf>,
        /// Read the token from standard input.
        #[arg(long)]
        with_token: bool,
        /// Don't check the token with the host.
        #[arg(long)]
        no_verify: bool,
    },
    /// Sign an account out, and delete its token.
    Logout { account: String },
    /// The accounts signed in (* marks the one this terminal uses).
    #[command(visible_alias = "ls")]
    List {
        #[arg(long)]
        json: bool,
    },
    /// Make this terminal use an account (needs the shell function: gitsession init).
    #[command(visible_alias = "switch")]
    Use { account: String },
    /// Stop using an account in this terminal.
    Off,
    /// The account this terminal uses.
    #[command(visible_alias = "whoami")]
    Status,
    /// Print the variables that make a terminal use an account: eval "$(gitsession env alice)".
    Env {
        account: String,
        /// sh, bash, zsh, fish or powershell (default: this terminal's).
        #[arg(long)]
        shell: Option<String>,
    },
    /// Open a new shell that uses an account; exit it to go back.
    Shell { account: String },
    /// Run one command as an account: gitsession exec alice -- git push
    Exec {
        account: String,
        #[arg(trailing_var_arg = true, required = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Print the shell function to add to your shell's startup file.
    Init {
        /// sh, bash, zsh, fish or powershell (default: this terminal's).
        shell: Option<String>,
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
    match run(cli.command) {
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
        Command::Login {
            host,
            user,
            alias,
            name,
            email,
            ssh_key,
            with_token,
            no_verify,
        } => login(
            host, user, alias, name, email, ssh_key, with_token, no_verify,
        ),
        Command::Logout { account } => {
            let mut store = Store::open();
            let id = store.find(&account)?.id.clone();
            tokens::delete(store.dir(), &id)?;
            store.remove(&id);
            store.save()?;
            eprintln!("Signed out {id}.");
            if std::env::var("GITSESSION_ACCOUNT").is_ok_and(|a| a == id) {
                eprintln!("This terminal still points at it: run gitsession off.");
            }
            Ok(())
        }
        Command::List { json } => {
            let store = Store::open();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&store.accounts).map_err(|e| e.to_string())?
                );
                return Ok(());
            }
            if store.accounts.is_empty() {
                eprintln!("No account is signed in. Add one: gitsession login");
                return Ok(());
            }
            let here = std::env::var("GITSESSION_ACCOUNT").unwrap_or_default();
            let width = store.accounts.iter().map(|a| a.id.len()).max().unwrap_or(0);
            for a in &store.accounts {
                let mark = if a.id == here { "*" } else { " " };
                println!(
                    "{mark} {:width$}  {} on {}  <{}>",
                    a.id, a.username, a.host, a.email
                );
            }
            Ok(())
        }
        Command::Use { account } => {
            let store = Store::open();
            let account = store.find(&account)?;
            let shell = Shell::current();
            let script = session::set_script(&session::terminal_env(account, &exe()), shell);
            if std::env::var_os("GITSESSION_WRAPPED").is_none() {
                return Err(format!(
                    "a program can't change the terminal it runs in, so `use` needs the shell \
                     function. Add it once to your shell's startup file:\n\n  \
                     eval \"$(gitsession init)\"\n\nor, for this terminal only:\n\n  \
                     eval \"$(gitsession env {})\"",
                    account.id
                ));
            }
            // Clear the previous account's variables first (its SSH key, say).
            if let Ok(old) = std::env::var("GITSESSION_VARS") {
                print!("{}", session::unset_script(&old, shell));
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
                return Err("`off` needs the shell function: eval \"$(gitsession init)\"".into());
            }
            match std::env::var("GITSESSION_VARS") {
                Ok(names) => {
                    print!("{}", session::unset_script(&names, Shell::current()));
                    eprintln!("This terminal uses git's own settings again.");
                }
                Err(_) => eprintln!("This terminal wasn't using an account."),
            }
            Ok(())
        }
        Command::Status => {
            let Ok(id) = std::env::var("GITSESSION_ACCOUNT") else {
                eprintln!("This terminal uses git's own settings (no gitsession account).");
                return Ok(());
            };
            let store = Store::open();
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
                ),
                Err(_) => println!("{id} (signed out since: run gitsession off)"),
            }
            Ok(())
        }
        Command::Env { account, shell } => {
            let store = Store::open();
            let account = store.find(&account)?;
            let shell = shell_named(shell.as_deref())?;
            print!(
                "{}",
                session::set_script(&session::terminal_env(account, &exe()), shell)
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
            let status = std::process::Command::new(&program)
                .envs(session::terminal_env(account, &exe()))
                .status()
                .map_err(|e| format!("Could not start {program}: {e}"))?;
            eprintln!("Back to this terminal's own account.");
            exit_with(status)
        }
        Command::Exec { account, command } => {
            let store = Store::open();
            let account = store.find(&account)?;
            let (program, args) = command.split_first().ok_or("Nothing to run.")?;
            let status = std::process::Command::new(program)
                .args(args)
                .envs(session::terminal_env(account, &exe()))
                .status()
                .map_err(|e| format!("Could not run {program}: {e}"))?;
            exit_with(status)
        }
        Command::Init { shell } => {
            print!(
                "{}",
                session::init_script(&exe(), shell_named(shell.as_deref())?)
            );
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

fn exit_with(status: std::process::ExitStatus) -> Result<(), String> {
    if status.success() {
        Ok(())
    } else {
        std::process::exit(status.code().unwrap_or(1))
    }
}

#[allow(clippy::too_many_arguments)]
fn login(
    host: String,
    user: Option<String>,
    alias: Option<String>,
    name: Option<String>,
    email: Option<String>,
    ssh_key: Option<PathBuf>,
    with_token: bool,
    no_verify: bool,
) -> Result<(), String> {
    let host = normalize_host(&host);
    let token = if with_token {
        let mut t = String::new();
        std::io::stdin()
            .read_to_string(&mut t)
            .map_err(|e| e.to_string())?;
        t.trim().to_string()
    } else {
        if let Some(url) = token_page(&host) {
            eprintln!("Create a token at {url}");
        }
        read_hidden(&format!("Personal access token for {host}: "))?
    };
    if token.is_empty() {
        return Err("No token given.".into());
    }

    let profile = if !no_verify && verify::can_check(&host) {
        let p = verify::check(&host, &token)?;
        eprintln!("The token belongs to {} on {host}.", p.username);
        p
    } else {
        verify::Profile::default()
    };
    let username = match user.or_else(|| Some(profile.username.clone()).filter(|u| !u.is_empty())) {
        Some(u) => u,
        None => ask(&format!("Your user name on {host}: "))?,
    };
    if !profile.username.is_empty() && !profile.username.eq_ignore_ascii_case(&username) {
        return Err(format!(
            "The token belongs to {}, not {username}.",
            profile.username
        ));
    }
    let name = match name.or_else(|| Some(profile.name.clone()).filter(|n| !n.is_empty())) {
        Some(n) => n,
        None => ask_or("Name for commits", &username)?,
    };
    let email = match email.or_else(|| Some(profile.email.clone()).filter(|e| !e.is_empty())) {
        Some(e) => e,
        None => ask("Email for commits: ")?,
    };
    if username.trim().is_empty() || email.trim().is_empty() {
        return Err("A user name and an email are needed.".into());
    }
    let ssh_key = match ssh_key {
        Some(k) => {
            let k = std::fs::canonicalize(&k).map_err(|e| format!("{}: {e}", k.display()))?;
            Some(k.to_string_lossy().into_owned())
        }
        None => None,
    };
    let id = alias.unwrap_or_else(|| format!("{username}@{host}"));
    if id.trim().is_empty() || id.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("An account's name can't have spaces.".into());
    }

    let account = Account {
        id: id.clone(),
        host: host.clone(),
        username: username.trim().to_string(),
        name: name.trim().to_string(),
        email: email.trim().to_string(),
        ssh_key,
        added: unix_now(),
    };
    // Read the accounts again just before writing: another terminal may have added one.
    let mut store = Store::open();
    tokens::save(store.dir(), &id, &token)?;
    store.upsert(account);
    store.save()?;
    eprintln!(
        "Signed in {id}. The token is kept in {}.",
        tokens::where_kept(store.dir())
    );
    eprintln!("Use it in a terminal: gitsession use {id}");
    Ok(())
}

fn token_page(host: &str) -> Option<String> {
    if host == "github.com" {
        Some("https://github.com/settings/tokens/new?scopes=repo,workflow,user:email&description=gitsession".into())
    } else if host.contains("gitlab") {
        Some(format!(
            "https://{host}/-/user_settings/personal_access_tokens"
        ))
    } else {
        None
    }
}

fn ask(prompt: &str) -> Result<String, String> {
    if !std::io::stdin().is_terminal() {
        return Err(format!(
            "{} is needed (pass it as an option).",
            prompt.trim_end_matches([':', ' '])
        ));
    }
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    Ok(line.trim().to_string())
}

fn ask_or(what: &str, default: &str) -> Result<String, String> {
    let answer = ask(&format!("{what} [{default}]: "))?;
    Ok(if answer.is_empty() {
        default.to_string()
    } else {
        answer
    })
}

/// Reads a line without showing it.
fn read_hidden(prompt: &str) -> Result<String, String> {
    if !std::io::stdin().is_terminal() {
        return Err("No terminal to type the token in: pass it with --with-token.".into());
    }
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();
    #[cfg(unix)]
    let hidden = std::process::Command::new("stty")
        .arg("-echo")
        .stdin(std::process::Stdio::inherit())
        .status()
        .is_ok_and(|s| s.success());
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line);
    #[cfg(unix)]
    if hidden {
        let _ = std::process::Command::new("stty")
            .arg("echo")
            .stdin(std::process::Stdio::inherit())
            .status();
        eprintln!();
    }
    read.map_err(|e| e.to_string())?;
    Ok(line.trim().to_string())
}
