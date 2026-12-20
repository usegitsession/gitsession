//! Keys made for an account: an SSH key for its SSH remotes, and a GPG key its commits are
//! signed with. They are made with the system's own `ssh-keygen` and `gpg`, and kept where
//! those keep them (`~/.ssh`, the GPG keyring): gitsession only remembers which is whose.
//!
//! A key that is there already is used again, never replaced: a key already added to the
//! host keeps working.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Whether a new key gets a passphrase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Passphrase {
    /// `ssh-keygen` or `gpg` asks for one (an empty one is allowed by ssh-keygen).
    Ask,
    /// None: the key works without being unlocked (in an IDE, say).
    None,
}

/// An account's SSH key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshKey {
    pub private: PathBuf,
    /// The public key, one line: what is added to the host.
    pub public: String,
    /// Whether it was made now (or was there already).
    pub new: bool,
}

/// An account's GPG key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpgKey {
    pub fingerprint: String,
    /// The public key, ASCII-armoured: what is added to the host.
    pub public: String,
    pub new: bool,
}

/// `id` with anything but letters, digits, `.`, `-` and `_` replaced: safe in a file name.
fn safe(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Where an account's SSH key is made: `~/.ssh/gitsession_<account>`.
pub fn ssh_key_path(home: &Path, id: &str) -> PathBuf {
    home.join(".ssh").join(format!("gitsession_{}", safe(id)))
}

/// The SSH key at `path`: made with ssh-keygen (ed25519) when it isn't there yet.
pub fn ssh_key(path: &Path, comment: &str, passphrase: Passphrase) -> Result<SshKey, String> {
    let public_path = PathBuf::from(format!("{}.pub", path.display()));
    let new = !path.exists();
    if new {
        if let Some(dir) = path.parent() {
            crate::account::make_private_dir(dir)?;
        }
        let mut cmd = Command::new("ssh-keygen");
        cmd.args(["-q", "-t", "ed25519", "-C", comment, "-f"])
            .arg(path);
        if passphrase == Passphrase::None {
            cmd.args(["-N", ""]).stdin(Stdio::null());
        }
        let status = cmd
            .status()
            .map_err(|e| format!("Could not run ssh-keygen (is OpenSSH installed?): {e}"))?;
        if !status.success() {
            return Err("ssh-keygen didn't make the key.".into());
        }
    } else if !public_path.exists() {
        // Only the private key: its public half can be worked out again.
        let out = Command::new("ssh-keygen")
            .arg("-y")
            .arg("-f")
            .arg(path)
            .stdin(Stdio::inherit())
            .output()
            .map_err(|e| format!("Could not run ssh-keygen: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "{} isn't an SSH private key ssh-keygen can read.",
                path.display()
            ));
        }
        std::fs::write(&public_path, &out.stdout)
            .map_err(|e| format!("Could not write {}: {e}", public_path.display()))?;
    }
    let public = std::fs::read_to_string(&public_path)
        .map_err(|e| format!("Could not read {}: {e}", public_path.display()))?
        .trim()
        .to_string();
    Ok(SshKey {
        private: path.to_path_buf(),
        public,
        new,
    })
}

/// Who the host says the SSH key belongs to: `ssh -T git@host` with that key only.
/// `Ok(user)` when the host knows it, `Err` with what it said otherwise.
pub fn ssh_check(host: &str, key: &Path) -> Result<String, String> {
    let host = host.split(':').next().unwrap_or(host);
    // -F /dev/null: the user's ssh config (its own IdentityFile lines) is left out, so the
    // host sees this key and no other.
    let out = Command::new("ssh")
        .args([
            "-T",
            "-F",
            "/dev/null",
            "-o",
            "IdentitiesOnly=yes",
            "-o",
            "BatchMode=yes",
        ])
        .args([
            "-o",
            "StrictHostKeyChecking=accept-new",
            "-o",
            "ConnectTimeout=15",
        ])
        .arg("-i")
        .arg(key)
        .arg(format!("git@{host}"))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not run ssh: {e}"))?;
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    ssh_greeting_user(&said).ok_or_else(|| {
        // The host's last word ("Permission denied (publickey)."), not ssh's chatter.
        said.lines()
            .rev()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("no answer")
            .to_string()
    })
}

/// The user name in a host's greeting: GitHub's "Hi alice! You've successfully
/// authenticated", GitLab's "Welcome to GitLab, @alice!".
pub fn ssh_greeting_user(said: &str) -> Option<String> {
    let user = if let Some(rest) = said.split("Hi ").nth(1) {
        rest.split('!').next()?
    } else {
        said.split(", @").nth(1)?.split('!').next()?
    };
    let user = user.trim();
    (!user.is_empty() && !user.contains(char::is_whitespace)).then(|| user.to_string())
}

fn gpg() -> Command {
    let mut cmd = Command::new("gpg");
    cmd.stdin(Stdio::null());
    cmd
}

/// Whether gpg has the secret key `fingerprint`.
pub fn gpg_has(fingerprint: &str) -> bool {
    gpg()
        .args(["--batch", "--list-secret-keys", fingerprint])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The GPG key `known` (when gpg still has it), or a new one for `name <email>`: ed25519,
/// for signing, valid two years.
pub fn gpg_key(
    known: Option<&str>,
    name: &str,
    email: &str,
    passphrase: Passphrase,
) -> Result<GpgKey, String> {
    if let Some(fpr) = known.filter(|f| gpg_has(f)) {
        return Ok(GpgKey {
            fingerprint: fpr.to_string(),
            public: gpg_export(fpr)?,
            new: false,
        });
    }
    let user_id = format!("{name} <{email}>");
    let mut cmd = gpg();
    cmd.args(["--batch", "--status-fd", "1"]);
    if passphrase == Passphrase::None {
        cmd.args(["--passphrase", "", "--pinentry-mode", "loopback"]);
    }
    cmd.args(["--quick-generate-key", &user_id, "ed25519", "sign", "2y"])
        .stderr(Stdio::inherit());
    let out = cmd
        .output()
        .map_err(|e| format!("Could not run gpg (install GnuPG first: brew install gnupg): {e}"))?;
    let status = String::from_utf8_lossy(&out.stdout);
    let fingerprint =
        created_fingerprint(&status).ok_or_else(|| "gpg didn't make the key.".to_string())?;
    Ok(GpgKey {
        public: gpg_export(&fingerprint)?,
        fingerprint,
        new: true,
    })
}

/// The fingerprint in gpg's `[GNUPG:] KEY_CREATED P <fingerprint>` status line.
fn created_fingerprint(status: &str) -> Option<String> {
    status.lines().find_map(|l| {
        let mut words = l.split_whitespace();
        (words.next() == Some("[GNUPG:]") && words.next() == Some("KEY_CREATED"))
            .then(|| words.nth(1).map(str::to_string))
            .flatten()
    })
}

fn gpg_export(fingerprint: &str) -> Result<String, String> {
    let out = gpg()
        .args(["--batch", "--armor", "--export", fingerprint])
        .output()
        .map_err(|e| format!("Could not run gpg: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() && text.contains("BEGIN PGP PUBLIC KEY BLOCK") {
        Ok(text)
    } else {
        Err(format!("gpg couldn't export the key {fingerprint}."))
    }
}

/// Whether browsers and the clipboard are off (`GITSESSION_HEADLESS=1`): for scripts and tests.
fn headless() -> bool {
    std::env::var_os("GITSESSION_HEADLESS").is_some_and(|v| !v.is_empty() && v != "0")
}

/// Opens `url` in the user's browser. `false` when it couldn't.
pub fn open_url(url: &str) -> bool {
    if headless() {
        return false;
    }
    let mut cmd = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", ""]);
        c
    } else {
        Command::new("xdg-open")
    };
    cmd.arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Puts `text` on the clipboard. `false` when it couldn't.
pub fn copy(text: &str) -> bool {
    if headless() {
        return false;
    }
    let tools: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else if cfg!(windows) {
        &[("clip", &[])]
    } else {
        &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    };
    tools.iter().any(|(tool, args)| {
        let Ok(mut child) = Command::new(tool)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            let _ = stdin.write_all(text.as_bytes());
        }
        child.wait().is_ok_and(|s| s.success())
    })
}

/// The host's settings pages for adding keys, when gitsession knows them.
pub struct KeyPages {
    pub ssh: String,
    pub gpg: String,
    /// The menu path to them, for the steps printed.
    pub path: &'static str,
}

pub fn key_pages(host: &str) -> Option<KeyPages> {
    if host == "github.com" {
        Some(KeyPages {
            ssh: "https://github.com/settings/ssh/new".into(),
            gpg: "https://github.com/settings/gpg/new".into(),
            path: "your profile picture (top right) → Settings → SSH and GPG keys",
        })
    } else if host.contains("gitlab") {
        Some(KeyPages {
            ssh: format!("https://{host}/-/user_settings/ssh_keys"),
            gpg: format!("https://{host}/-/user_settings/gpg_keys"),
            path: "your avatar → Edit profile → SSH Keys (or GPG Keys)",
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_greetings_name_the_user() {
        assert_eq!(
            ssh_greeting_user(
                "Hi alice! You've successfully authenticated, but GitHub does not provide shell access."
            ),
            Some("alice".into())
        );
        assert_eq!(
            ssh_greeting_user("Welcome to GitLab, @bob!"),
            Some("bob".into())
        );
        assert_eq!(
            ssh_greeting_user("git@github.com: Permission denied (publickey)."),
            None
        );
    }

    #[test]
    fn a_key_file_name_is_safe() {
        assert_eq!(
            ssh_key_path(Path::new("/h"), "alice@github.com"),
            Path::new("/h/.ssh/gitsession_alice_github.com")
        );
        assert_eq!(
            ssh_key_path(Path::new("/h"), "../x"),
            Path::new("/h/.ssh/gitsession_.._x")
        );
    }

    #[test]
    fn the_new_keys_fingerprint_is_read_from_gpgs_status() {
        let status = "[GNUPG:] KEY_CONSIDERED X 0\n[GNUPG:] KEY_CREATED P 0123ABCD0123ABCD0123ABCD0123ABCD0123ABCD\n";
        assert_eq!(
            created_fingerprint(status).as_deref(),
            Some("0123ABCD0123ABCD0123ABCD0123ABCD0123ABCD")
        );
        assert_eq!(created_fingerprint("nothing"), None);
    }

    #[test]
    fn an_ssh_key_is_made_once_and_then_used_again() {
        if Command::new("ssh-keygen").arg("-?").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".ssh/gitsession_alice");
        let made = ssh_key(&path, "alice@github.com (gitsession)", Passphrase::None).unwrap();
        assert!(
            made.new
                && made.public.starts_with("ssh-ed25519 ")
                && made.public.ends_with("(gitsession)")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "only the owner reads the private key");
        }
        let again = ssh_key(&path, "ignored", Passphrase::None).unwrap();
        assert!(!again.new);
        assert_eq!(again.public, made.public, "the same key, not replaced");

        // Only the private half: the public one is worked out again.
        std::fs::remove_file(dir.path().join(".ssh/gitsession_alice.pub")).unwrap();
        assert_eq!(
            ssh_key(&path, "x", Passphrase::None)
                .unwrap()
                .public
                .split(' ')
                .nth(1),
            made.public.split(' ').nth(1)
        );
    }
}
