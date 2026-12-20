//! Where the tokens are kept: the login Keychain on macOS, a file only its owner can read
//! elsewhere (or anywhere, with `GITSESSION_TOKEN_STORE=file`).
//!
//! On macOS the Keychain is reached through `/usr/bin/security`, for writing and for
//! reading. The item then trusts that one program, so any process that reads it through
//! `security` (a terminal, an IDE) gets the token without a Keychain prompt.

use std::path::{Path, PathBuf};

const SERVICE: &str = "gitsession";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Keychain,
    File,
}

pub fn backend() -> Backend {
    let forced_file = std::env::var("GITSESSION_TOKEN_STORE").is_ok_and(|v| v == "file");
    if cfg!(target_os = "macos") && !forced_file {
        Backend::Keychain
    } else {
        Backend::File
    }
}

/// A short description of where tokens go, for messages.
pub fn where_kept(dir: &Path) -> String {
    match backend() {
        Backend::Keychain => "the macOS Keychain".into(),
        Backend::File => format!("{} (readable only by you)", tokens_dir(dir).display()),
    }
}

pub fn save(dir: &Path, id: &str, token: &str) -> Result<(), String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("The token is empty.".into());
    }
    if token
        .chars()
        .any(|c| c.is_control() || c == '"' || c == '\\')
    {
        return Err(
            "The token has characters a token can't have (quotes, backslashes or line breaks)."
                .into(),
        );
    }
    match backend() {
        Backend::Keychain => keychain::save(id, token),
        Backend::File => file_save(dir, id, token),
    }
}

pub fn load(dir: &Path, id: &str) -> Result<String, String> {
    match backend() {
        Backend::Keychain => keychain::load(id),
        Backend::File => std::fs::read_to_string(token_path(dir, id))
            .map(|t| t.trim().to_string())
            .map_err(|_| format!("No token is saved for {id}: sign in again (gitsession login).")),
    }
}

/// Whether a token is saved for `id`, without reading it.
pub fn exists(dir: &Path, id: &str) -> bool {
    match backend() {
        Backend::Keychain => keychain::exists(id),
        Backend::File => token_path(dir, id).is_file(),
    }
}

pub fn delete(dir: &Path, id: &str) -> Result<(), String> {
    match backend() {
        Backend::Keychain => keychain::delete(id),
        Backend::File => match std::fs::remove_file(token_path(dir, id)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Could not delete the token: {e}")),
        },
    }
}

fn tokens_dir(dir: &Path) -> PathBuf {
    dir.join("tokens")
}

/// The token file of `id`: its name is the id with anything unusual replaced, so an id
/// can never point outside the folder.
fn token_path(dir: &Path, id: &str) -> PathBuf {
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe = if safe.starts_with('.') {
        format!("_{safe}")
    } else {
        safe
    };
    tokens_dir(dir).join(safe)
}

fn file_save(dir: &Path, id: &str, token: &str) -> Result<(), String> {
    let folder = tokens_dir(dir);
    crate::account::make_private_dir(dir)?;
    crate::account::make_private_dir(&folder)?;
    let path = token_path(dir, id);
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut f = options
            .open(&tmp)
            .map_err(|e| format!("Could not save the token: {e}"))?;
        f.write_all(token.as_bytes())
            .map_err(|e| format!("Could not save the token: {e}"))?;
    }
    std::fs::rename(&tmp, &path).map_err(|e| format!("Could not save the token: {e}"))
}

mod keychain {
    use super::SERVICE;
    use std::io::Write;
    use std::process::{Command, Stdio};

    const SECURITY: &str = "/usr/bin/security";

    /// Saves through `security -i`, which reads its command on stdin: the token never
    /// appears in a process list.
    pub fn save(id: &str, token: &str) -> Result<(), String> {
        let line = format!(
            "add-generic-password -U -s \"{SERVICE}\" -a \"{}\" -l \"gitsession: {}\" -w \"{token}\"\n",
            quote(id),
            quote(id)
        );
        let mut child = Command::new(SECURITY)
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Could not reach the Keychain: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(line.as_bytes())
                .map_err(|e| format!("Could not reach the Keychain: {e}"))?;
        }
        let out = child
            .wait_with_output()
            .map_err(|e| format!("Could not reach the Keychain: {e}"))?;
        let err = String::from_utf8_lossy(&out.stderr);
        if out.status.success() && !err.to_lowercase().contains("error") {
            Ok(())
        } else {
            Err(format!("The Keychain refused the token: {}", err.trim()))
        }
    }

    pub fn load(id: &str) -> Result<String, String> {
        let out = Command::new(SECURITY)
            .args(["find-generic-password", "-s", SERVICE, "-a", id, "-w"])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("Could not reach the Keychain: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            Err(format!(
                "No token is saved for {id} in the Keychain: sign in again (gitsession login)."
            ))
        }
    }

    /// Looks the item up without asking for its secret: no Keychain prompt.
    pub fn exists(id: &str) -> bool {
        Command::new(SECURITY)
            .args(["find-generic-password", "-s", SERVICE, "-a", id])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    pub fn delete(id: &str) -> Result<(), String> {
        // Gone already is fine.
        let _ = Command::new(SECURITY)
            .args(["delete-generic-password", "-s", SERVICE, "-a", id])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        Ok(())
    }

    /// `text` inside double quotes for `security -i`.
    fn quote(text: &str) -> String {
        text.replace('\\', "\\\\").replace('"', "\\\"")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_files_stay_in_their_folder() {
        let dir = Path::new("/x");
        assert_eq!(
            token_path(dir, "alice@github.com"),
            Path::new("/x/tokens/alice@github.com")
        );
        assert_eq!(
            token_path(dir, "../../etc/passwd"),
            Path::new("/x/tokens/_.._.._etc_passwd")
        );
        assert_eq!(token_path(dir, "a/b"), Path::new("/x/tokens/a_b"));
    }

    #[test]
    fn a_token_file_is_written_read_and_deleted() {
        let dir = tempfile::tempdir().unwrap();
        file_save(dir.path(), "alice@github.com", "ghp_secret").unwrap();
        let path = token_path(dir.path(), "alice@github.com");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "ghp_secret");
        // `exists` follows the backend; the file store is the one under test here.
        if backend() == Backend::File {
            assert!(exists(dir.path(), "alice@github.com"));
            assert!(!exists(dir.path(), "bob@github.com"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "only the owner reads a token");
        }
    }
}
