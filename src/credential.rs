//! git's credential helper protocol: git writes `key=value` lines describing what it needs
//! (`protocol=https`, `host=github.com`...), and the helper answers with
//! `username=` and `password=` lines, or with nothing to let git look elsewhere.

use crate::Account;
use std::collections::HashMap;

pub fn parse(input: &str) -> HashMap<String, String> {
    input
        .lines()
        .take_while(|l| !l.is_empty())
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// Whether git's request is for `account`: https, to the account's host (and port).
pub fn is_for(request: &HashMap<String, String>, account: &Account) -> bool {
    let https = request.get("protocol").is_some_and(|p| p == "https");
    let host = request
        .get("host")
        .is_some_and(|h| h.eq_ignore_ascii_case(&account.host));
    // A user name in the remote's URL (https://bob@github.com/...) names another account.
    let user = request
        .get("username")
        .is_none_or(|u| u.is_empty() || u.eq_ignore_ascii_case(&account.username));
    https && host && user
}

/// The answer to a `get`.
pub fn answer(account: &Account, token: &str) -> String {
    format!("username={}\npassword={token}\n", account.username)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alice() -> Account {
        Account {
            id: "a".into(),
            host: "github.com".into(),
            username: "alice".into(),
            name: "Alice".into(),
            email: "a@example.com".into(),
            ssh_key: None,
            gpg_key: None,
            added: 0,
        }
    }

    #[test]
    fn only_https_requests_for_the_accounts_host_are_answered() {
        let ok = parse("protocol=https\nhost=github.com\npath=org/repo.git\n\n");
        assert!(is_for(&ok, &alice()));
        assert!(!is_for(
            &parse("protocol=https\nhost=gitlab.com\n"),
            &alice()
        ));
        assert!(!is_for(
            &parse("protocol=http\nhost=github.com\n"),
            &alice()
        ));
        assert!(!is_for(
            &parse("protocol=https\nhost=github.com\nusername=bob\n"),
            &alice()
        ));
        assert_eq!(answer(&alice(), "t0k"), "username=alice\npassword=t0k\n");
    }
}
