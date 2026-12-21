//! Signing an account in with a token, and out, without asking anything: for programs
//! (an IDE's git pane) rather than the terminal. `gitsession login` asks for what it
//! doesn't know; here it is given, or the sign-in says what is missing.
//!
//! The rules are the terminal's: the token is checked with GitHub and GitLab and tells
//! who it belongs to; signing an account in again updates it and keeps what it had (its
//! SSH and GPG keys); no other account is touched, and two sign-ins at once both count.

use crate::account::{Account, Store, normalize_host, unix_now};
use crate::verify::Profile;
use std::path::Path;

/// Where tokens go. [`Saved`] is the real one: the Keychain on macOS, a private file
/// elsewhere (`tokens`).
pub trait Tokens {
    fn save(&self, id: &str, token: &str) -> Result<(), String>;
    fn delete(&self, id: &str) -> Result<(), String>;
}

/// Tokens kept where gitsession keeps them, for the accounts in `dir`.
pub struct Saved<'a>(pub &'a Path);

impl Tokens for Saved<'_> {
    fn save(&self, id: &str, token: &str) -> Result<(), String> {
        crate::tokens::save(self.0, id, token)
    }
    fn delete(&self, id: &str) -> Result<(), String> {
        crate::tokens::delete(self.0, id)
    }
}

/// A sign-in with a token. Only `host` and `token` are needed on GitHub and GitLab: the
/// token says the rest. Elsewhere the user name and email are needed too.
#[derive(Debug, Clone, Default)]
pub struct TokenSignIn {
    pub host: String,
    pub token: String,
    /// The user name on the host (read from the token on GitHub and GitLab).
    pub username: Option<String>,
    /// A short name for the account (default: user@host).
    pub alias: Option<String>,
    /// The name and email commits use (read from the token when it says).
    pub name: Option<String>,
    pub email: Option<String>,
}

fn given(v: &Option<String>) -> Option<String> {
    v.as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

/// Signs an account in with a token, and saves it with the accounts in `dir`.
///
/// `check` asks the host who the token belongs to (`verify::check`); it is only called for
/// hosts gitsession can check (`verify::can_check`).
pub fn with_token(
    dir: &Path,
    tokens: &dyn Tokens,
    sign_in: &TokenSignIn,
    check: impl Fn(&str, &str) -> Result<Profile, String>,
) -> Result<Account, String> {
    let host = normalize_host(&sign_in.host);
    if host.is_empty() {
        return Err("Give the git host, such as github.com.".into());
    }
    let token = sign_in.token.trim();
    if token.is_empty() {
        return Err("Paste the token.".into());
    }
    let store = Store::open_at(dir);
    if let Some(problem) = store.problem() {
        return Err(problem.to_string());
    }
    let profile = if crate::verify::can_check(&host) {
        check(&host, token)?
    } else {
        Profile::default()
    };
    let alias = given(&sign_in.alias);
    // The account it updates: the one named, or the one with this user on this host.
    let named = alias
        .as_deref()
        .and_then(|a| store.accounts.iter().find(|acc| acc.id == a))
        .cloned();
    let username = given(&sign_in.username)
        .or_else(|| Some(profile.username.clone()).filter(|u| !u.is_empty()))
        .or_else(|| named.as_ref().map(|e| e.username.clone()))
        .ok_or_else(|| {
            format!("Give your user name on {host}: gitsession can't read it from the token there.")
        })?;
    if !profile.username.is_empty() && !profile.username.eq_ignore_ascii_case(&username) {
        return Err(format!(
            "The token belongs to {}, not {username}.",
            profile.username
        ));
    }
    let existing = named.or_else(|| {
        if alias.is_some() {
            return None;
        }
        let on_host =
            |acc: &&Account| acc.host == host && acc.username.eq_ignore_ascii_case(&username);
        // The plain user@host account first, then another name for the same user.
        store
            .accounts
            .iter()
            .find(|acc| acc.id == format!("{username}@{host}"))
            .or_else(|| store.accounts.iter().find(on_host))
            .cloned()
    });
    if let Some(e) = &existing
        && e.host != host
    {
        return Err(format!("{} is an account on {}, not {host}.", e.id, e.host));
    }
    let id = alias
        .clone()
        .or_else(|| existing.as_ref().map(|e| e.id.clone()))
        .unwrap_or_else(|| format!("{username}@{host}"));
    if id.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("An account's name can't have spaces.".into());
    }
    let first = |given_value: Option<String>, from_token: &str, kept: Option<&str>| {
        given_value
            .or_else(|| Some(from_token.to_string()).filter(|v| !v.is_empty()))
            .or_else(|| kept.map(str::to_string).filter(|v| !v.is_empty()))
    };
    let name = first(
        given(&sign_in.name),
        &profile.name,
        existing.as_ref().map(|e| e.name.as_str()),
    )
    .unwrap_or_else(|| username.clone());
    let email = first(given(&sign_in.email), &profile.email, existing.as_ref().map(|e| e.email.as_str()))
        .ok_or_else(|| {
            if profile.username.is_empty() {
                "Give the email your commits use.".to_string()
            } else {
                "Give the email your commits use: the token doesn't say (on GitHub, the user:email scope lets it).".to_string()
            }
        })?;

    // The token first: an account is never saved without one.
    tokens.save(&id, token)?;
    let saved = Store::update(dir, |store| {
        let mut acc = store
            .accounts
            .iter()
            .find(|acc| acc.id == id)
            .cloned()
            .unwrap_or_else(|| Account {
                id: id.clone(),
                host: host.clone(),
                username: String::new(),
                name: String::new(),
                email: String::new(),
                ssh_key: None,
                gpg_key: None,
                added: unix_now(),
            });
        acc.host = host.clone();
        acc.username = username.clone();
        acc.name = name.clone();
        acc.email = email.clone();
        store.upsert(acc.clone());
        Ok(acc)
    });
    if saved.is_err() && existing.is_none() {
        let _ = tokens.delete(&id);
    }
    saved
}

/// Signs an account out: it leaves the accounts in `dir` and its token is deleted. Its SSH
/// and GPG keys stay (they are the user's, and may be in use elsewhere).
pub fn sign_out(dir: &Path, tokens: &dyn Tokens, account: &str) -> Result<Account, String> {
    let store = Store::open_at(dir);
    let gone = store.find(account)?.clone();
    // The account first: if that fails, its token is still there to sign in with.
    Store::update(dir, |s| {
        s.remove(&gone.id);
        Ok(())
    })?;
    tokens.delete(&gone.id)?;
    Ok(gone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Memory(RefCell<BTreeMap<String, String>>);
    impl Tokens for Memory {
        fn save(&self, id: &str, token: &str) -> Result<(), String> {
            self.0.borrow_mut().insert(id.into(), token.into());
            Ok(())
        }
        fn delete(&self, id: &str) -> Result<(), String> {
            self.0.borrow_mut().remove(id);
            Ok(())
        }
    }
    impl Memory {
        fn get(&self, id: &str) -> Option<String> {
            self.0.borrow().get(id).cloned()
        }
    }

    /// GitHub as a stand-in: each token belongs to the user named in it.
    fn github(_host: &str, token: &str) -> Result<Profile, String> {
        match token.strip_prefix("ghp_") {
            Some(user) => Ok(Profile {
                username: user.into(),
                name: format!("{user} Example"),
                email: format!("{user}@example.com"),
            }),
            None => Err("GitHub rejected this token: it is wrong, expired or revoked.".into()),
        }
    }

    fn sign(host: &str, token: &str) -> TokenSignIn {
        TokenSignIn {
            host: host.into(),
            token: token.into(),
            ..Default::default()
        }
    }

    #[test]
    fn the_token_says_who_it_is_and_every_account_stays_signed_in() {
        let dir = tempfile::tempdir().unwrap();
        let t = Memory::default();
        let alice = with_token(dir.path(), &t, &sign("github.com", "ghp_alice"), github).unwrap();
        assert_eq!(alice.id, "alice@github.com");
        assert_eq!(alice.email, "alice@example.com");
        let work = with_token(
            dir.path(),
            &t,
            &TokenSignIn {
                alias: Some("work".into()),
                ..sign("github.com", "ghp_bob")
            },
            github,
        )
        .unwrap();
        assert_eq!(work.id, "work");
        let store = Store::open_at(dir.path());
        assert_eq!(store.accounts.len(), 2);
        assert_eq!(t.get("alice@github.com").as_deref(), Some("ghp_alice"));
        assert_eq!(t.get("work").as_deref(), Some("ghp_bob"));
    }

    #[test]
    fn signing_in_again_updates_the_account_and_keeps_its_keys() {
        let dir = tempfile::tempdir().unwrap();
        let t = Memory::default();
        with_token(
            dir.path(),
            &t,
            &TokenSignIn {
                alias: Some("work".into()),
                ..sign("github.com", "ghp_bob")
            },
            github,
        )
        .unwrap();
        Store::update(dir.path(), |s| {
            let mut a = s.find("work")?.clone();
            a.ssh_key = Some("/keys/id_work".into());
            a.gpg_key = Some("ABC123".into());
            s.upsert(a);
            Ok(())
        })
        .unwrap();
        // Bob again, without naming the account: it is the same one.
        let again = with_token(dir.path(), &t, &sign("github.com", "ghp_bob"), github).unwrap();
        assert_eq!(again.id, "work");
        assert_eq!(again.ssh_key.as_deref(), Some("/keys/id_work"));
        assert_eq!(again.gpg_key.as_deref(), Some("ABC123"));
        assert_eq!(Store::open_at(dir.path()).accounts.len(), 1);
    }

    #[test]
    fn a_wrong_or_someone_elses_token_saves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let t = Memory::default();
        let err = with_token(dir.path(), &t, &sign("github.com", "nope"), github).unwrap_err();
        assert!(err.contains("rejected"), "{err}");
        let err = with_token(
            dir.path(),
            &t,
            &TokenSignIn {
                username: Some("alice".into()),
                ..sign("github.com", "ghp_mallory")
            },
            github,
        )
        .unwrap_err();
        assert!(err.contains("belongs to mallory"), "{err}");
        assert!(Store::open_at(dir.path()).accounts.is_empty());
        assert!(t.0.borrow().is_empty());
    }

    #[test]
    fn another_host_needs_the_user_name_and_email() {
        let dir = tempfile::tempdir().unwrap();
        let t = Memory::default();
        let never = |_: &str, _: &str| -> Result<Profile, String> { panic!("can't be checked") };
        let err = with_token(dir.path(), &t, &sign("git.example.com", "tok"), never).unwrap_err();
        assert!(err.contains("user name"), "{err}");
        let err = with_token(
            dir.path(),
            &t,
            &TokenSignIn {
                username: Some("carol".into()),
                ..sign("git.example.com", "tok")
            },
            never,
        )
        .unwrap_err();
        assert!(err.contains("email"), "{err}");
        let carol = with_token(
            dir.path(),
            &t,
            &TokenSignIn {
                username: Some("carol".into()),
                email: Some("carol@example.com".into()),
                ..sign("https://git.example.com/", "tok")
            },
            never,
        )
        .unwrap();
        assert_eq!(carol.id, "carol@git.example.com");
        assert_eq!(carol.name, "carol", "the user name when no name is given");
    }

    #[test]
    fn sign_out_removes_only_that_account_and_its_token() {
        let dir = tempfile::tempdir().unwrap();
        let t = Memory::default();
        with_token(dir.path(), &t, &sign("github.com", "ghp_alice"), github).unwrap();
        with_token(dir.path(), &t, &sign("github.com", "ghp_bob"), github).unwrap();
        let gone = sign_out(dir.path(), &t, "alice@github.com").unwrap();
        assert_eq!(gone.id, "alice@github.com");
        let store = Store::open_at(dir.path());
        assert_eq!(
            store
                .accounts
                .iter()
                .map(|a| a.id.as_str())
                .collect::<Vec<_>>(),
            ["bob@github.com"]
        );
        assert_eq!(t.get("alice@github.com"), None);
        assert_eq!(t.get("bob@github.com").as_deref(), Some("ghp_bob"));
        assert!(sign_out(dir.path(), &t, "alice@github.com").is_err());
    }
}
