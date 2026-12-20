//! The accounts signed in: who they are, on which host. Tokens are kept apart (`tokens`).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A git account signed in with gitsession.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// How the account is named in commands: `alice@github.com`, or the alias given at login.
    pub id: String,
    /// `github.com`, `gitlab.com`, `git.example.com:8443`...
    pub host: String,
    /// The user name on the host (sent with the token over https).
    pub username: String,
    /// The name commits are signed with.
    pub name: String,
    /// The email commits are signed with.
    pub email: String,
    /// A private key for SSH remotes, used only by this account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_key: Option<String>,
    /// The GPG key this account's commits are signed with (its fingerprint).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpg_key: Option<String>,
    /// When it was signed in (Unix seconds).
    #[serde(default)]
    pub added: u64,
}

/// Where gitsession keeps its files: `$GITSESSION_HOME`, or `~/.gitsession`.
pub fn home_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("GITSESSION_HOME").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    home.join(".gitsession")
}

/// The accounts file, read once.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
    pub accounts: Vec<Account>,
    /// Why the accounts file couldn't be read, when it is there but damaged: it is then
    /// never written over, so the accounts in it aren't lost.
    problem: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    #[serde(default)]
    accounts: Vec<Account>,
}

impl Store {
    pub fn open() -> Self {
        Self::open_at(&home_dir())
    }

    pub fn open_at(dir: &Path) -> Self {
        let path = dir.join("accounts.json");
        let damaged = |why: String| {
            format!(
                "{} can't be read ({why}). Fix it, or move it away to start again; \
                 gitsession won't change it until then.",
                path.display()
            )
        };
        let (accounts, problem) = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<File>(&text) {
                Ok(file) => (file.accounts, None),
                Err(e) => (Vec::new(), Some(damaged(e.to_string()))),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(), None),
            Err(e) => (Vec::new(), Some(damaged(e.to_string()))),
        };
        Self {
            dir: dir.to_path_buf(),
            accounts,
            problem,
        }
    }

    /// Why the accounts file couldn't be read, if it couldn't.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Writes the accounts: to a file of its own first, then renamed over the old one, so
    /// a terminal reading it at the same moment never sees half of it.
    pub fn save(&self) -> Result<(), String> {
        if let Some(problem) = &self.problem {
            return Err(problem.clone());
        }
        make_private_dir(&self.dir)?;
        let text = serde_json::to_string_pretty(&File {
            accounts: self.accounts.clone(),
        })
        .map_err(|e| e.to_string())?;
        let tmp = self
            .dir
            .join(format!("accounts.json.{}.tmp", std::process::id()));
        std::fs::write(&tmp, text).map_err(|e| format!("Could not save the accounts: {e}"))?;
        std::fs::rename(&tmp, self.dir.join("accounts.json"))
            .map_err(|e| format!("Could not save the accounts: {e}"))
    }

    /// The account `key` names: its id, or its user name (`alice`) or `alice@host` when only
    /// one account matches.
    pub fn find(&self, key: &str) -> Result<&Account, String> {
        let key = key.trim();
        if let Some(a) = self.accounts.iter().find(|a| a.id == key) {
            return Ok(a);
        }
        let matches: Vec<&Account> = self
            .accounts
            .iter()
            .filter(|a| {
                a.username.eq_ignore_ascii_case(key)
                    || format!("{}@{}", a.username, a.host).eq_ignore_ascii_case(key)
            })
            .collect();
        match matches.as_slice() {
            [one] => Ok(one),
            [] => Err(if let Some(problem) = &self.problem {
                problem.clone()
            } else if self.accounts.is_empty() {
                format!("No account \"{key}\": none is signed in yet (gitsession login).")
            } else {
                format!(
                    "No account \"{key}\". Signed in: {}.",
                    self.accounts
                        .iter()
                        .map(|a| a.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }),
            many => Err(format!(
                "\"{key}\" could be {}: use one of these names.",
                many.iter()
                    .map(|a| a.id.as_str())
                    .collect::<Vec<_>>()
                    .join(" or ")
            )),
        }
    }

    /// Reads the accounts, lets `change` change them, and saves them, with the accounts file
    /// locked all along: two terminals signing in at the same moment both keep their
    /// account, and every account already signed in stays as it is.
    pub fn update<T>(
        dir: &Path,
        change: impl FnOnce(&mut Store) -> Result<T, String>,
    ) -> Result<T, String> {
        make_private_dir(dir)?;
        let _lock = Lock::take(&dir.join("accounts.lock"))?;
        let mut store = Self::open_at(dir);
        if let Some(problem) = store.problem() {
            return Err(problem.to_string());
        }
        let out = change(&mut store)?;
        store.save()?;
        Ok(out)
    }

    /// Adds `account`, or replaces the one with the same id.
    pub fn upsert(&mut self, account: Account) {
        match self.accounts.iter_mut().find(|a| a.id == account.id) {
            Some(old) => *old = account,
            None => self.accounts.push(account),
        }
    }

    pub fn remove(&mut self, id: &str) -> Option<Account> {
        let i = self.accounts.iter().position(|a| a.id == id)?;
        Some(self.accounts.remove(i))
    }
}

/// A lock file, taken while the accounts are changed; removed when dropped.
struct Lock(PathBuf);

impl Lock {
    fn take(path: &Path) -> Result<Self, String> {
        let started = std::time::Instant::now();
        loop {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
            {
                Ok(_) => return Ok(Self(path.to_path_buf())),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    // A lock left by a program that stopped halfway is old: take it over.
                    let stale = std::fs::metadata(path)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .is_some_and(|age| age > std::time::Duration::from_secs(30));
                    if stale {
                        let _ = std::fs::remove_file(path);
                    } else if started.elapsed() > std::time::Duration::from_secs(10) {
                        return Err(format!(
                            "Another gitsession is changing the accounts ({} is there). Try again.",
                            path.display()
                        ));
                    } else {
                        std::thread::sleep(std::time::Duration::from_millis(25));
                    }
                }
                Err(e) => return Err(format!("Could not lock the accounts: {e}")),
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `host` as accounts keep it: no scheme, no trailing slash, lower case.
pub fn normalize_host(host: &str) -> String {
    let h = host.trim();
    let h = h
        .strip_prefix("https://")
        .or_else(|| h.strip_prefix("http://"))
        .unwrap_or(h);
    let h = h.trim_end_matches('/');
    if h.is_empty() {
        "github.com".into()
    } else {
        h.to_lowercase()
    }
}

/// Creates `dir`, readable only by its owner.
pub(crate) fn make_private_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str, user: &str, host: &str) -> Account {
        Account {
            id: id.into(),
            host: host.into(),
            username: user.into(),
            name: user.into(),
            email: format!("{user}@example.com"),
            ssh_key: None,
            gpg_key: None,
            added: 0,
        }
    }

    #[test]
    fn accounts_are_saved_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_at(dir.path());
        assert!(store.accounts.is_empty());
        store.upsert(account("alice@github.com", "alice", "github.com"));
        store.upsert(account("work", "alice", "gitlab.com"));
        store.save().unwrap();
        let again = Store::open_at(dir.path());
        assert_eq!(again.accounts, store.accounts);
    }

    #[test]
    fn an_account_is_found_by_id_or_by_an_unambiguous_user_name() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_at(dir.path());
        store.upsert(account("alice@github.com", "alice", "github.com"));
        store.upsert(account("work", "alice", "gitlab.com"));
        store.upsert(account("bob@github.com", "bob", "github.com"));
        assert_eq!(store.find("work").unwrap().host, "gitlab.com");
        assert_eq!(store.find("bob").unwrap().id, "bob@github.com");
        assert_eq!(store.find("alice@gitlab.com").unwrap().id, "work");
        assert!(store.find("alice").unwrap_err().contains("could be"));
        assert!(store.find("carol").unwrap_err().contains("Signed in"));
    }

    #[test]
    fn a_login_again_replaces_the_account() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_at(dir.path());
        store.upsert(account("a", "alice", "github.com"));
        let mut newer = account("a", "alice", "github.com");
        newer.email = "new@example.com".into();
        store.upsert(newer);
        assert_eq!(store.accounts.len(), 1);
        assert_eq!(store.accounts[0].email, "new@example.com");
        assert!(store.remove("a").is_some());
        assert!(store.remove("a").is_none());
    }

    #[test]
    fn a_damaged_accounts_file_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("accounts.json");
        let damaged = "{ \"accounts\": [, { \"id\": \"alice@github.com\" } ] }";
        std::fs::write(&path, damaged).unwrap();
        let mut store = Store::open_at(dir.path());
        assert!(store.problem().unwrap().contains("can't be read"));
        assert!(store.find("alice").unwrap_err().contains("can't be read"));
        store.upsert(account("bob@github.com", "bob", "github.com"));
        assert!(store.save().is_err());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            damaged,
            "left as it was"
        );

        // No file yet is no problem.
        let fresh = tempfile::tempdir().unwrap();
        assert!(Store::open_at(fresh.path()).problem().is_none());
    }

    #[test]
    fn sign_ins_at_the_same_moment_all_keep_their_account() {
        let dir = tempfile::tempdir().unwrap();
        Store::update(dir.path(), |s| {
            s.upsert(account("first", "first", "github.com"));
            Ok(())
        })
        .unwrap();
        let threads: Vec<_> = (0..16)
            .map(|i| {
                let dir = dir.path().to_path_buf();
                std::thread::spawn(move || {
                    Store::update(&dir, |s| {
                        let name = format!("user{i}");
                        s.upsert(account(&name, &name, "github.com"));
                        Ok(())
                    })
                    .unwrap()
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let store = Store::open_at(dir.path());
        assert_eq!(store.accounts.len(), 17, "none lost");
        assert!(store.find("first").is_ok());
        assert!(
            !dir.path().join("accounts.lock").exists(),
            "the lock is let go"
        );
    }

    #[test]
    fn hosts_are_written_one_way() {
        assert_eq!(normalize_host("https://GitHub.com/"), "github.com");
        assert_eq!(normalize_host(""), "github.com");
        assert_eq!(
            normalize_host("git.example.com:8443"),
            "git.example.com:8443"
        );
    }
}
