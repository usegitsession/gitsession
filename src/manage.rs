//! Looking after accounts once they are signed in: check them, print a token, rename an
//! account, change its details, and pin a repository to one.

use gitsession::session;
use gitsession::{Account, Store, keys, tokens, verify};
use std::path::{Path, PathBuf};
use std::process::Command;

/// `gitsession check [account]`: whether each way an account signs in still works.
pub fn check(account: Option<&str>) -> Result<(), String> {
    let store = Store::open();
    if let Some(problem) = store.problem() {
        return Err(problem.to_string());
    }
    let accounts: Vec<&Account> = match account {
        Some(name) => vec![store.find(name)?],
        None => store.accounts.iter().collect(),
    };
    if accounts.is_empty() {
        eprintln!("No account is signed in. Add one: gitsession login");
        return Ok(());
    }
    let mut problems = 0;
    for a in accounts {
        println!("{}  ({} on {})", a.id, a.username, a.host);
        let mut report = |ok: bool, what: String| {
            println!("  {} {what}", if ok { "✓" } else { "✗" });
            if !ok {
                problems += 1;
            }
        };
        if tokens::exists(store.dir(), &a.id) {
            if verify::can_check(&a.host) {
                match tokens::load(store.dir(), &a.id).and_then(|t| verify::check(&a.host, &t)) {
                    Ok(p) if p.username.eq_ignore_ascii_case(&a.username) => {
                        report(true, format!("token works: signed in as {}", p.username))
                    }
                    Ok(p) => report(
                        false,
                        format!("token works, but for {}, not {}", p.username, a.username),
                    ),
                    Err(e) => report(false, format!("token: {e} Sign in again: gitsession login")),
                }
            } else {
                report(
                    true,
                    format!("token saved (gitsession can't check tokens for {})", a.host),
                );
            }
        } else if a.ssh_key.is_none() {
            report(
                false,
                "no token saved: sign in again with gitsession login".into(),
            );
        }
        if let Some(key) = &a.ssh_key {
            if !Path::new(key).exists() {
                report(false, format!("SSH key {key} is missing"));
            } else {
                match keys::ssh_check(&a.host, Path::new(key)) {
                    Ok(user) => report(
                        true,
                        format!("SSH key {key} works: {} knows it as {user}", a.host),
                    ),
                    Err(said) => report(
                        false,
                        format!("SSH key {key}: {said} (is it added to the account's settings?)"),
                    ),
                }
            }
        }
        if let Some(fpr) = &a.gpg_key {
            if keys::gpg_has(fpr) {
                report(true, format!("GPG key {fpr} is in your keyring"));
            } else {
                report(false, format!("GPG key {fpr} is no longer in your keyring"));
            }
        }
    }
    match problems {
        0 => Ok(()),
        1 => Err("1 problem found.".into()),
        n => Err(format!("{n} problems found.")),
    }
}

/// `gitsession token <account>`: the account's token, for scripts and other tools.
pub fn token(account: &str) -> Result<(), String> {
    let store = Store::open();
    let a = store.find(account)?;
    if !tokens::exists(store.dir(), &a.id) {
        return Err(format!(
            "{} has no token saved{}.",
            a.id,
            if a.ssh_key.is_some() {
                " (it signs in with an SSH key)"
            } else {
                ""
            }
        ));
    }
    println!("{}", tokens::load(store.dir(), &a.id)?);
    Ok(())
}

/// An account's name must work in a shell and as a file name.
pub fn valid_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("An account's name can't be empty or have spaces.".into());
    }
    Ok(())
}

/// `gitsession rename <account> <new-name>`: the account and its token, under a new name.
pub fn rename(account: &str, new: &str) -> Result<(), String> {
    let new = new.trim();
    valid_name(new)?;
    let store = Store::open();
    let old = store.find(account)?.id.clone();
    if old == new {
        eprintln!("{old} has that name already.");
        return Ok(());
    }
    if store.accounts.iter().any(|a| a.id == new) {
        return Err(format!("There is an account named {new} already."));
    }
    // The token under the new name first, so a failure never leaves the account without it.
    let token = if tokens::exists(store.dir(), &old) {
        let t = tokens::load(store.dir(), &old)?;
        tokens::save(store.dir(), new, &t)?;
        true
    } else {
        false
    };
    let renamed = Store::update(store.dir(), |s| {
        if s.accounts.iter().any(|a| a.id == new) {
            return Err(format!("There is an account named {new} already."));
        }
        let a = s
            .accounts
            .iter_mut()
            .find(|a| a.id == old)
            .ok_or_else(|| format!("{old} was signed out meanwhile."))?;
        a.id = new.to_string();
        Ok(())
    });
    if let Err(e) = renamed {
        if token {
            let _ = tokens::delete(store.dir(), new);
        }
        return Err(e);
    }
    if token {
        tokens::delete(store.dir(), &old)?;
    }
    eprintln!("{old} is now {new}.");
    if std::env::var("GITSESSION_ACCOUNT").is_ok_and(|a| a == old) {
        eprintln!("This terminal used it by its old name: run gitsession switch-account {new}.");
    }
    eprintln!("Repositories pinned to it by its old name: run gitsession pin {new} in them.");
    Ok(())
}

/// What `gitsession edit` changes; `None` keeps what the account has.
#[derive(Default)]
pub struct Changes {
    pub name: Option<String>,
    pub email: Option<String>,
    pub user: Option<String>,
    pub ssh_key: Option<Option<PathBuf>>,
    pub gpg_key: Option<Option<String>>,
}

/// `gitsession edit <account> ...`: the name and email commits use, its user name, its
/// SSH key and its GPG key.
pub fn edit(account: &str, c: Changes) -> Result<(), String> {
    let store = Store::open();
    let id = store.find(account)?.id.clone();
    let ssh_key = match c.ssh_key {
        Some(Some(path)) => {
            let path = std::path::absolute(&path).unwrap_or(path);
            if !path.is_file() {
                return Err(format!("There is no SSH key at {}.", path.display()));
            }
            Some(Some(path.to_string_lossy().into_owned()))
        }
        Some(None) => Some(None),
        None => None,
    };
    if let Some(Some(fpr)) = &c.gpg_key
        && !keys::gpg_has(fpr)
    {
        return Err(format!(
            "gpg has no secret key {fpr}: see gpg --list-secret-keys, or make one with gitsession login gpg-key."
        ));
    }
    let nothing = c.name.is_none()
        && c.email.is_none()
        && c.user.is_none()
        && ssh_key.is_none()
        && c.gpg_key.is_none();
    if nothing {
        return Err(
            "Nothing to change: give --name, --email, --user, --ssh-key, --no-ssh-key, --gpg-key or --no-gpg-key."
                .into(),
        );
    }
    let a = Store::update(store.dir(), |s| {
        let a = s
            .accounts
            .iter_mut()
            .find(|a| a.id == id)
            .ok_or_else(|| format!("{id} was signed out meanwhile."))?;
        if let Some(v) = c.name {
            a.name = v.trim().to_string();
        }
        if let Some(v) = c.email {
            a.email = v.trim().to_string();
        }
        if let Some(v) = c.user {
            a.username = v.trim().to_string();
        }
        if let Some(v) = ssh_key {
            a.ssh_key = v;
        }
        if let Some(v) = c.gpg_key {
            a.gpg_key = v;
        }
        Ok(a.clone())
    })?;
    eprintln!(
        "{}: commits as {} <{}>, signs in to {} as {}{}{}.",
        a.id,
        a.name,
        a.email,
        a.host,
        a.username,
        a.ssh_key
            .as_ref()
            .map(|k| format!(", SSH key {k}"))
            .unwrap_or_default(),
        a.gpg_key
            .as_ref()
            .map(|k| format!(", GPG key {k}"))
            .unwrap_or_default()
    );
    if std::env::var("GITSESSION_ACCOUNT").is_ok_and(|x| x == a.id) {
        eprintln!(
            "This terminal has the old details: run gitsession switch-account {}.",
            a.id
        );
    }
    Ok(())
}

const PIN_FILE: &str = "gitsession.config";

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("Could not run git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// The folder of the repository `dir` is in that holds its config (shared by worktrees).
fn config_dir(dir: &Path) -> Result<PathBuf, String> {
    git(
        dir,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .map(PathBuf::from)
    .map_err(|_| "This folder isn't in a git repository.".to_string())
}

fn included(dir: &Path) -> bool {
    git(dir, &["config", "--local", "--get-all", "include.path"])
        .is_ok_and(|paths| paths.lines().any(|p| p.trim() == PIN_FILE))
}

/// `gitsession pin <account>`: this repository uses the account in every terminal and in
/// the IDE (with "Git's own settings"), until `gitsession unpin`. The settings go in a file
/// of their own that the repository's config includes, so its own settings stay as they are.
pub fn pin(account: &str, exe: &Path) -> Result<(), String> {
    let store = Store::open();
    let a = store.find(account)?;
    let here = std::env::current_dir().map_err(|e| e.to_string())?;
    let dir = config_dir(&here)?;
    let file = dir.join(PIN_FILE);
    let new = dir.join(format!("{PIN_FILE}.new"));
    let _ = std::fs::remove_file(&new);
    let file_arg = new.to_string_lossy().into_owned();
    for (key, value) in session::repo_entries(a, exe) {
        git(
            &here,
            &["config", "--file", &file_arg, "--add", &key, &value],
        )?;
    }
    std::fs::rename(&new, &file).map_err(|e| format!("Could not write {}: {e}", file.display()))?;
    if !included(&here) {
        git(
            &here,
            &["config", "--local", "--add", "include.path", PIN_FILE],
        )?;
    }
    eprintln!(
        "This repository now uses {}: commits as {} <{}>, signs in to {} as {}.",
        a.id, a.name, a.email, a.host, a.username
    );
    eprintln!(
        "A terminal switched to another account still uses that one here. Undo: gitsession unpin"
    );
    Ok(())
}

/// `gitsession unpin`: the repository uses git's own settings again.
pub fn unpin() -> Result<(), String> {
    let here = std::env::current_dir().map_err(|e| e.to_string())?;
    let dir = config_dir(&here)?;
    let file = dir.join(PIN_FILE);
    let was = pinned(&here);
    if included(&here) {
        git(
            &here,
            &[
                "config",
                "--local",
                "--unset-all",
                "include.path",
                r"^gitsession\.config$",
            ],
        )?;
    }
    let _ = std::fs::remove_file(&file);
    match was {
        Some(id) => eprintln!("This repository no longer uses {id}."),
        None => eprintln!("This repository wasn't pinned to an account."),
    }
    Ok(())
}

/// The account the repository `dir` is pinned to.
pub fn pinned(dir: &Path) -> Option<String> {
    let file = config_dir(dir).ok()?.join(PIN_FILE);
    if !file.exists() || !included(dir) {
        return None;
    }
    git(
        dir,
        &[
            "config",
            "--file",
            &file.to_string_lossy(),
            "--get",
            "gitsession.account",
        ],
    )
    .ok()
}
