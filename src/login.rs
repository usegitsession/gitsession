//! `gitsession login`: with a token (pasted, or made in the browser), or with a new SSH or
//! GPG key added to the account by hand.
//!
//! Every way only adds or updates the one account it is for: the accounts signed in
//! before stay as they are, and signing an account in again keeps what it had (its SSH
//! key, its GPG key) unless it is given a new one.

use clap::{Args, ValueEnum};
use gitsession::account::{normalize_host, unix_now};
use gitsession::keys::{self, Passphrase};
use gitsession::{Account, Store, device, tokens, verify};
use std::io::{BufRead, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum)]
pub enum Method {
    /// Paste a personal access token (the default with --with-token, or on other hosts).
    Token,
    /// Sign in in your browser: press Enter, approve, done (the default on GitHub and GitLab).
    Browser,
    /// Make an SSH key for the account; add it to the account's settings.
    SshKey,
    /// Make a GPG key the account's commits are signed with; add it to its settings.
    GpgKey,
}

#[derive(Args)]
pub struct LoginArgs {
    /// How to sign in: browser (the default on GitHub and GitLab), token, ssh-key or gpg-key.
    #[arg(value_enum)]
    method: Option<Method>,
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
    /// A private key for SSH remotes. With `login ssh-key`: where to make it, or an
    /// existing key to use.
    #[arg(long)]
    ssh_key: Option<PathBuf>,
    /// Read the token from standard input.
    #[arg(long)]
    with_token: bool,
    /// Don't check the token with the host.
    #[arg(long)]
    no_verify: bool,
    /// `login browser`: the client ID of your GitHub OAuth App with Device Flow on
    /// (default: $GITSESSION_GITHUB_CLIENT_ID).
    #[arg(long)]
    client_id: Option<String>,
    /// `login ssh-key` / `login gpg-key`: make the key without a passphrase.
    #[arg(long)]
    no_passphrase: bool,
}

const GITHUB: &str = "https://github.com";

pub fn run(a: LoginArgs) -> Result<(), String> {
    let host = normalize_host(&a.host);
    // Before anything is asked: an accounts file that can't be read is not written over.
    if let Some(problem) = Store::open().problem() {
        return Err(problem.to_string());
    }
    match a
        .method
        .unwrap_or_else(|| default_method(a.with_token, &host))
    {
        Method::Token => {
            let token = typed_token(&a, &host)?;
            with_token(&a, &host, token)
        }
        Method::Browser => {
            let token = browser_token(&a, &host)?;
            with_token(&a, &host, token)
        }
        Method::SshKey => ssh_key(&a, &host),
        Method::GpgKey => gpg_key(&a, &host),
    }
}

/// How `gitsession login` signs in when no way is named: in the browser where gitsession
/// can open a sign-in page for the host (GitHub, GitLab), else by pasting a token. A token
/// given on standard input (`--with-token`) is always used as it is.
fn default_method(with_token: bool, host: &str) -> Method {
    if with_token || token_page(host).is_none() {
        Method::Token
    } else {
        Method::Browser
    }
}

// ---------------------------------------------------------------------------------------
// Tokens
// ---------------------------------------------------------------------------------------

fn typed_token(a: &LoginArgs, host: &str) -> Result<String, String> {
    if a.with_token {
        let mut t = String::new();
        std::io::stdin()
            .read_to_string(&mut t)
            .map_err(|e| e.to_string())?;
        return Ok(t.trim().to_string());
    }
    if let Some(url) = token_page(host) {
        eprintln!("Create a token at {url}");
        eprintln!("(or let gitsession open it: gitsession login browser)");
    }
    read_hidden(&format!("Personal access token for {host}: "))
}

/// A token made in the browser: GitHub's device flow when there is an OAuth App to sign in
/// with, or else the host's page for a new token, opened with what it needs ticked.
fn browser_token(a: &LoginArgs, host: &str) -> Result<String, String> {
    if host == "github.com"
        && let Some(client_id) = device::client_id(a.client_id.clone())
    {
        let code = device::start(GITHUB, &client_id, device::SCOPES)?;
        let copied = keys::copy(&code.user_code);
        eprintln!(
            "\nYour one-time code:  {}{}\n",
            code.user_code,
            if copied {
                "   (copied: paste it on the page)"
            } else {
                ""
            }
        );
        open_on_enter(&code.verification_uri, "and enter the code");
        eprintln!("Waiting for you to approve gitsession on GitHub...");
        let token = device::wait(GITHUB, &client_id, &code, std::thread::sleep)?;
        eprintln!("Approved.");
        return Ok(token);
    }
    let Some(url) = token_page(host) else {
        return Err(format!(
            "gitsession can't open a sign-in page for {host}. Make a token in its settings, then: \
             gitsession login --host {host}"
        ));
    };
    eprintln!(
        "The page where {host} makes a token will open, with what gitsession needs already \
         ticked.\nMake the token there (\"Generate token\"), copy it, and paste it here."
    );
    open_on_enter(&url, "");
    read_hidden("Paste the token: ")
}

/// Signs in with `token`: checks it, saves it, and adds (or updates) the account.
fn with_token(a: &LoginArgs, host: &str, token: String) -> Result<(), String> {
    if token.is_empty() {
        return Err("No token given.".into());
    }
    let profile = if !a.no_verify && verify::can_check(host) {
        let p = verify::check(host, &token)?;
        eprintln!("The token belongs to {} on {host}.", p.username);
        p
    } else {
        verify::Profile::default()
    };
    let store = Store::open();
    let who = who(a, host, &profile, &store, true)?;
    let ssh_key = match &a.ssh_key {
        Some(k) => Some(absolute(k, true)?),
        None => None,
    };
    let dir = store.dir().to_path_buf();
    tokens::save(&dir, &who.id, &token)?;
    let id = save(&dir, &who, host, |acc| {
        if ssh_key.is_some() {
            acc.ssh_key = ssh_key.clone();
        }
    })?;
    eprintln!(
        "Signed in {id}. The token is kept in {}.",
        tokens::where_kept(&dir)
    );
    signed_in_note(&id, &dir);
    Ok(())
}

// ---------------------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------------------

fn passphrase(a: &LoginArgs) -> Passphrase {
    if a.no_passphrase || !std::io::stdin().is_terminal() {
        Passphrase::None
    } else {
        Passphrase::Ask
    }
}

fn ssh_key(a: &LoginArgs, host: &str) -> Result<(), String> {
    let store = Store::open();
    let who = who(a, host, &verify::Profile::default(), &store, false)?;
    let path = match (
        &a.ssh_key,
        who.existing.as_ref().and_then(|e| e.ssh_key.clone()),
    ) {
        (Some(given), _) => PathBuf::from(absolute(given, false)?),
        (None, Some(kept)) => PathBuf::from(kept),
        (None, None) => keys::ssh_key_path(&home(), &who.id),
    };
    let pass = passphrase(a);
    if !path.exists() {
        eprintln!("Making an SSH key for {} at {}...", who.id, path.display());
        if pass == Passphrase::Ask {
            eprintln!("(A passphrase protects it; press Enter twice for none.)");
        }
    }
    let key = keys::ssh_key(&path, &format!("{} (gitsession)", who.id), pass)?;
    let dir = store.dir().to_path_buf();
    let private = key.private.to_string_lossy().into_owned();
    let id = save(&dir, &who, host, |acc| acc.ssh_key = Some(private.clone()))?;

    let copied = keys::copy(&key.public);
    eprintln!(
        "\n{} SSH key{}:\n",
        if key.new { "The new" } else { "The account's" },
        if copied {
            " (copied to the clipboard)"
        } else {
            ""
        }
    );
    println!("{}", key.public);
    eprintln!();
    match keys::key_pages(host) {
        Some(pages) => {
            eprintln!("Add it to your {host} account:");
            eprintln!("  1. Open {}", pages.ssh);
            eprintln!("     (or {} → New SSH key)", pages.path);
            eprintln!(
                "  2. Title: a name for this computer, e.g. \"{}\"",
                computer_title()
            );
            eprintln!("  3. Key type: Authentication Key");
            eprintln!(
                "  4. Key: paste the line above{}",
                if copied {
                    " (it is on your clipboard)"
                } else {
                    ""
                }
            );
            eprintln!("  5. Click \"Add SSH key\" ({host} may ask for your password or 2FA)\n");
            open_on_enter(&pages.ssh, "");
        }
        None => eprintln!("Add it to your account's settings on {host}, under SSH keys.\n"),
    }
    eprintln!(
        "Use SSH remotes with this account, like git@{}:OWNER/REPO.git",
        host.split(':').next().unwrap_or(host)
    );
    if key.new && pass == Passphrase::Ask && cfg!(target_os = "macos") {
        eprintln!(
            "If you gave it a passphrase, keep it in the Keychain so pushes don't ask:\n  \
             ssh-add --apple-use-keychain {}",
            path.display()
        );
    }
    if wait_enter("Once it's added, press Enter to check it with the host...") {
        match keys::ssh_check(host, &key.private) {
            Ok(user) if user.eq_ignore_ascii_case(&who.username) => {
                eprintln!("{host} knows this key as {user}: SSH works for {id}.")
            }
            Ok(user) => eprintln!(
                "{host} knows this key as {user}, not {}: was it added to the right account?",
                who.username
            ),
            Err(said) => eprintln!(
                "{host} doesn't know this key yet ({said}). Check later with:\n  \
                 ssh -T -i {} git@{}",
                key.private.display(),
                host.split(':').next().unwrap_or(host)
            ),
        }
    }
    signed_in_note(&id, &dir);
    Ok(())
}

fn gpg_key(a: &LoginArgs, host: &str) -> Result<(), String> {
    let store = Store::open();
    let who = who(a, host, &verify::Profile::default(), &store, false)?;
    let known = who.existing.as_ref().and_then(|e| e.gpg_key.clone());
    let pass = passphrase(a);
    if known.as_deref().is_none_or(|f| !keys::gpg_has(f)) {
        eprintln!("Making a GPG key for {} <{}>...", who.name, who.email);
    }
    let key = keys::gpg_key(known.as_deref(), &who.name, &who.email, pass)?;
    let dir = store.dir().to_path_buf();
    let fingerprint = key.fingerprint.clone();
    let id = save(&dir, &who, host, |acc| {
        acc.gpg_key = Some(fingerprint.clone())
    })?;

    let copied = keys::copy(&key.public);
    eprintln!(
        "\n{} GPG key {}{}:\n",
        if key.new { "The new" } else { "The account's" },
        key.fingerprint,
        if copied {
            " (copied to the clipboard)"
        } else {
            ""
        }
    );
    println!("{}", key.public);
    eprintln!();
    match keys::key_pages(host) {
        Some(pages) => {
            eprintln!("Add it to your {host} account:");
            eprintln!("  1. Open {}", pages.gpg);
            eprintln!("     (or {} → New GPG key)", pages.path);
            eprintln!(
                "  2. Title: a name for this key, e.g. \"{}\"",
                computer_title()
            );
            eprintln!(
                "  3. Key: paste the whole block above, from -----BEGIN to -----END{}",
                if copied {
                    " (it is on your clipboard)"
                } else {
                    ""
                }
            );
            eprintln!("  4. Click \"Add GPG key\"");
            eprintln!(
                "  {} must be a verified email of that account (Settings → Emails), or {host} \
                 shows the commits as Unverified.\n",
                who.email
            );
            open_on_enter(&pages.gpg, "");
        }
        None => eprintln!("Add it to your account's settings on {host}, under GPG keys.\n"),
    }
    eprintln!(
        "Commits and tags made as {id} (gitsession switch-account {id}, or picked in the IDE) \
         are signed with this key."
    );
    signed_in_note(&id, &dir);
    Ok(())
}

// ---------------------------------------------------------------------------------------
// Which account, and saving it
// ---------------------------------------------------------------------------------------

/// The account a login is for.
struct Who {
    id: String,
    username: String,
    name: String,
    email: String,
    /// The account as it is now, when it is signed in already.
    existing: Option<Account>,
}

/// Works out which account a login is for: from the options, the token's owner, the account
/// signed in already, or by asking.
fn who(
    a: &LoginArgs,
    host: &str,
    profile: &verify::Profile,
    store: &Store,
    by_token: bool,
) -> Result<Who, String> {
    let on_host = |acc: &&Account| acc.host == host;
    let by_key = |key: &str| {
        store
            .find(key)
            .ok()
            .filter(|acc| acc.host == host || a.alias.is_some())
            .cloned()
    };
    // An account named on the command line, or (for keys) picked from those on the host.
    let mut existing = a.alias.as_deref().and_then(by_key);
    let mut username = a
        .user
        .clone()
        .or_else(|| Some(profile.username.clone()).filter(|u| !u.is_empty()))
        .or_else(|| existing.as_ref().map(|e| e.username.clone()));
    if username.is_none() && !by_token {
        let here: Vec<&Account> = store.accounts.iter().filter(on_host).collect();
        let answer = if here.is_empty() {
            ask(&format!("Your user name on {host}: "))?
        } else {
            let names: Vec<&str> = here.iter().map(|acc| acc.id.as_str()).collect();
            ask(&format!(
                "Which account? Signed in on {host}: {}.\nType one of them, or a new user name: ",
                names.join(", ")
            ))?
        };
        existing = by_key(&answer);
        username = Some(existing.as_ref().map_or(answer, |e| e.username.clone()));
    }
    let username = match username {
        Some(u) => u,
        None => ask(&format!("Your user name on {host}: "))?,
    };
    let username = username.trim().to_string();
    if username.is_empty() {
        return Err("A user name is needed.".into());
    }
    if !profile.username.is_empty() && !profile.username.eq_ignore_ascii_case(&username) {
        return Err(format!(
            "The token belongs to {}, not {username}.",
            profile.username
        ));
    }
    let id = match (&a.alias, &existing) {
        (Some(alias), _) => alias.trim().to_string(),
        (None, Some(e)) => e.id.clone(),
        (None, None) => format!("{username}@{host}"),
    };
    if id.is_empty() || id.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("An account's name can't have spaces.".into());
    }
    let existing = existing.or_else(|| store.accounts.iter().find(|acc| acc.id == id).cloned());
    let first = |given: &Option<String>, from_token: &str, kept: Option<&str>| {
        given
            .clone()
            .or_else(|| Some(from_token.to_string()).filter(|v| !v.is_empty()))
            .or_else(|| kept.map(str::to_string))
    };
    let name = match first(
        &a.name,
        &profile.name,
        existing.as_ref().map(|e| e.name.as_str()),
    ) {
        Some(n) => n,
        None => ask_or("Name for commits", &username)?,
    };
    let email = match first(
        &a.email,
        &profile.email,
        existing.as_ref().map(|e| e.email.as_str()),
    ) {
        Some(e) => e,
        None => ask("Email for commits: ")?,
    };
    if email.trim().is_empty() {
        return Err("An email is needed.".into());
    }
    Ok(Who {
        id,
        username,
        name: name.trim().to_string(),
        email: email.trim().to_string(),
        existing,
    })
}

/// Adds the account, or updates it keeping what it had: under the accounts lock, so no
/// other account is touched and two logins at once both count.
fn save(
    dir: &Path,
    who: &Who,
    host: &str,
    change: impl Fn(&mut Account),
) -> Result<String, String> {
    Store::update(dir, |store| {
        let mut acc = store
            .accounts
            .iter()
            .find(|acc| acc.id == who.id)
            .cloned()
            .unwrap_or_else(|| Account {
                id: who.id.clone(),
                host: host.to_string(),
                username: String::new(),
                name: String::new(),
                email: String::new(),
                ssh_key: None,
                gpg_key: None,
                added: unix_now(),
            });
        acc.host = host.to_string();
        acc.username = who.username.clone();
        acc.name = who.name.clone();
        acc.email = who.email.clone();
        change(&mut acc);
        store.upsert(acc);
        Ok(who.id.clone())
    })
}

fn signed_in_note(id: &str, dir: &Path) {
    let others = Store::open_at(dir).accounts.len().saturating_sub(1);
    if others > 0 {
        eprintln!(
            "The {others} other account{} signed in stay{} signed in.",
            if others == 1 { "" } else { "s" },
            if others == 1 { "s" } else { "" }
        );
    }
    eprintln!("Switch a terminal to it: gitsession switch-account {id}");
}

// ---------------------------------------------------------------------------------------
// Little helpers
// ---------------------------------------------------------------------------------------

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

/// `path` made absolute (`~/` allowed). `must_exist`: it has to be there.
fn absolute(path: &Path, must_exist: bool) -> Result<String, String> {
    let text = path.to_string_lossy();
    let path = match text.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None => path.to_path_buf(),
    };
    if must_exist || path.exists() {
        let p = std::fs::canonicalize(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        return Ok(p.to_string_lossy().into_owned());
    }
    let abs = if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(path)
    };
    Ok(abs.to_string_lossy().into_owned())
}

fn computer_title() -> String {
    let host = std::process::Command::new("hostname")
        .arg("-s")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "this computer".into());
    format!("{host} (gitsession)")
}

pub fn token_page(host: &str) -> Option<String> {
    if host == "github.com" {
        Some(
            "https://github.com/settings/tokens/new?scopes=repo,workflow,read:user,user:email&description=gitsession"
                .into(),
        )
    } else if host.contains("gitlab") {
        Some(format!(
            "https://{host}/-/user_settings/personal_access_tokens?name=gitsession&scopes=api,read_user,write_repository"
        ))
    } else {
        None
    }
}

/// Asks the user to press Enter, then opens `url`; without a terminal, just shows it.
fn open_on_enter(url: &str, then: &str) {
    let then = if then.is_empty() {
        String::new()
    } else {
        format!(" {then}")
    };
    if wait_enter(&format!("Press Enter to open {url} in your browser...")) && keys::open_url(url) {
        if !then.is_empty() {
            eprintln!("Opened it: sign in there{then}.");
        }
    } else {
        eprintln!("Open {url}{then}.");
    }
}

/// Shows `prompt` and waits for Enter. `false` (at once) without a terminal.
fn wait_enter(prompt: &str) -> bool {
    if !std::io::stdin().is_terminal() {
        return false;
    }
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).is_ok()
}

fn ask(prompt: &str) -> Result<String, String> {
    if !std::io::stdin().is_terminal() {
        return Err(format!(
            "{} is needed (pass it as an option).",
            prompt
                .lines()
                .last()
                .unwrap_or(prompt)
                .trim_end_matches([':', ' '])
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

#[cfg(test)]
mod tests {
    use super::{Method, default_method};

    #[test]
    fn login_signs_in_in_the_browser_unless_told_otherwise() {
        assert_eq!(default_method(false, "github.com"), Method::Browser);
        assert_eq!(default_method(false, "gitlab.example.com"), Method::Browser);
        // A token piped in is used as it is, as scripts expect.
        assert_eq!(default_method(true, "github.com"), Method::Token);
        // A host gitsession can't open a sign-in page for: paste a token.
        assert_eq!(default_method(false, "git.example.com"), Method::Token);
    }
}
