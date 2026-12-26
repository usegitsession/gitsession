//! Browsing an account's host with its token: the organizations it can reach, the
//! repositories in them (with the URLs to clone), and a repository's commit history.
//!
//! Only the hosts gitsession can already check tokens for (see [`crate::verify`]): GitHub
//! and GitLab. The fetchers page through results (up to [`MAX_PAGES`]); the parsers that
//! read each host's JSON are kept pure so they can be tested without the network.

use crate::Account;
use crate::verify::{get, refused};
use serde_json::Value;

/// An organization (GitHub) or group (GitLab) the account can reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Org {
    /// The org login (GitHub) or full group path (GitLab).
    pub name: String,
    /// Repositories in it the account can see. `None` when they weren't counted.
    pub repos: Option<usize>,
}

/// A repository the account can reach, with the two URLs to clone it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    /// `owner/name` (GitHub) or the full path with namespace (GitLab).
    pub full_name: String,
    pub https_url: String,
    pub ssh_url: String,
    pub private: bool,
}

/// One commit in a repository's history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// A short commit id.
    pub id: String,
    pub author: String,
    /// The date, `YYYY-MM-DD`.
    pub date: String,
    /// The first line of the message.
    pub title: String,
}

/// Results are read a page at a time; this many per page.
const PER_PAGE: usize = 100;
/// At most this many pages, so a huge account can't make the tool run forever. A list that
/// fills every page is reported as "capped" by the caller.
pub const MAX_PAGES: usize = 20;
/// The most commits a single `log` asks for.
pub const MAX_LOG: usize = 100;

fn is_github(account: &Account) -> bool {
    account.host == "github.com"
}

/// The header that carries the token to `host`.
fn auth(host: &str, token: &str) -> (String, String) {
    if host == "github.com" {
        ("Authorization".into(), format!("Bearer {token}"))
    } else {
        ("PRIVATE-TOKEN".into(), token.to_string())
    }
}

/// The error for a non-200 answer. A 404 means the thing asked for is missing or hidden from
/// this account, so `missing` (when given) says what that thing was instead of the bare code.
fn failure(host: &str, status: u16, missing: Option<&str>) -> String {
    match (status, missing) {
        (404, Some(what)) => format!("{host} has no {what}, or this account cannot see it."),
        _ => refused(host, status),
    }
}

/// Fetch one JSON array from `url` (no paging), erroring on a non-200 answer. `missing`
/// names what was asked for, for the 404 message.
fn fetch_array(
    url: &str,
    host: &str,
    token: &str,
    missing: Option<&str>,
) -> Result<Vec<Value>, String> {
    let (hk, hv) = auth(host, token);
    let (status, body) = get(url, (&hk, &hv))?;
    if status != 200 {
        return Err(failure(host, status, missing));
    }
    Ok(body.as_array().cloned().unwrap_or_default())
}

/// Page through a list endpoint, gathering every item up to [`MAX_PAGES`] pages. The second
/// value is `true` when the cap was hit and there may be more.
fn fetch_pages(
    base: &str,
    host: &str,
    token: &str,
    missing: Option<&str>,
) -> Result<(Vec<Value>, bool), String> {
    let mut all = Vec::new();
    for page in 1..=MAX_PAGES {
        let sep = if base.contains('?') { '&' } else { '?' };
        let url = format!("{base}{sep}per_page={PER_PAGE}&page={page}");
        let items = fetch_array(&url, host, token, missing)?;
        let full = items.len() == PER_PAGE;
        all.extend(items);
        if !full {
            return Ok((all, false));
        }
    }
    Ok((all, true))
}

// -- organizations -----------------------------------------------------------------------

/// The organizations/groups the account can reach, each with the number of repositories in
/// it the account can see.
pub fn orgs(account: &Account, token: &str) -> Result<Vec<Org>, String> {
    let host = &account.host;
    if is_github(account) {
        let (items, _) = fetch_pages("https://api.github.com/user/orgs", host, token, None)?;
        github_org_logins(&items)
            .into_iter()
            .map(|login| {
                let url = format!("https://api.github.com/orgs/{login}/repos");
                let (repos, _) = fetch_pages(&url, host, token, None)?;
                Ok(Org {
                    name: login,
                    repos: Some(repos.len()),
                })
            })
            .collect()
    } else {
        let base = format!("https://{host}/api/v4/groups?min_access_level=10");
        let (items, _) = fetch_pages(&base, host, token, None)?;
        gitlab_groups(&items)
            .into_iter()
            .map(|(path, id)| {
                let url = format!("https://{host}/api/v4/groups/{id}/projects");
                let (repos, _) = fetch_pages(&url, host, token, None)?;
                Ok(Org {
                    name: path,
                    repos: Some(repos.len()),
                })
            })
            .collect()
    }
}

// -- repositories ------------------------------------------------------------------------

/// Every repository the account can reach, or only those in `org`. The second value is
/// `true` when the page cap was hit and the list may be incomplete.
pub fn repos(
    account: &Account,
    token: &str,
    org: Option<&str>,
) -> Result<(Vec<Repo>, bool), String> {
    let host = &account.host;
    if is_github(account) {
        let base = match org {
            Some(o) => format!("https://api.github.com/orgs/{o}/repos"),
            None => "https://api.github.com/user/repos?affiliation=owner,collaborator,organization_member".to_string(),
        };
        let missing = org.map(|o| format!("organization {o}"));
        let (items, capped) = fetch_pages(&base, host, token, missing.as_deref())?;
        Ok((github_repos(&items), capped))
    } else {
        let base = match org {
            Some(o) => format!("https://{host}/api/v4/groups/{}/projects", encode_path(o)),
            None => format!("https://{host}/api/v4/projects?membership=true"),
        };
        let missing = org.map(|o| format!("group {o}"));
        let (items, capped) = fetch_pages(&base, host, token, missing.as_deref())?;
        Ok((gitlab_repos(&items), capped))
    }
}

// -- commit history ----------------------------------------------------------------------

/// The latest commits on `repo` (an `owner/name` on GitHub, a full project path on GitLab),
/// on `branch` when given, newest first, up to `limit` (clamped to [`MAX_LOG`]).
pub fn commits(
    account: &Account,
    token: &str,
    repo: &str,
    branch: Option<&str>,
    limit: usize,
) -> Result<Vec<Commit>, String> {
    let host = &account.host;
    let limit = limit.clamp(1, MAX_LOG);
    // A 404 can't tell a missing repository from a missing branch, so name both.
    let missing = match branch {
        Some(b) => format!("repository {repo} with a branch {b}"),
        None => format!("repository {repo}"),
    };
    let missing = Some(missing.as_str());
    if is_github(account) {
        let mut url = format!("https://api.github.com/repos/{repo}/commits?per_page={limit}");
        if let Some(b) = branch {
            url.push_str(&format!("&sha={}", encode_component(b)));
        }
        Ok(github_commits(&fetch_array(&url, host, token, missing)?))
    } else {
        let mut url = format!(
            "https://{host}/api/v4/projects/{}/repository/commits?per_page={limit}",
            encode_path(repo)
        );
        if let Some(b) = branch {
            url.push_str(&format!("&ref_name={}", encode_component(b)));
        }
        Ok(gitlab_commits(&fetch_array(&url, host, token, missing)?))
    }
}

// -- pure parsers ------------------------------------------------------------------------

fn github_org_logins(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .filter_map(|o| o["login"].as_str().map(String::from))
        .collect()
}

/// `(full_path, id)` for each GitLab group.
fn gitlab_groups(items: &[Value]) -> Vec<(String, u64)> {
    items
        .iter()
        .filter_map(|g| {
            let path = g["full_path"].as_str()?;
            let id = g["id"].as_u64()?;
            Some((path.to_string(), id))
        })
        .collect()
}

fn github_repos(items: &[Value]) -> Vec<Repo> {
    items
        .iter()
        .filter_map(|r| {
            Some(Repo {
                full_name: r["full_name"].as_str()?.to_string(),
                https_url: r["clone_url"].as_str().unwrap_or_default().to_string(),
                ssh_url: r["ssh_url"].as_str().unwrap_or_default().to_string(),
                private: r["private"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

fn gitlab_repos(items: &[Value]) -> Vec<Repo> {
    items
        .iter()
        .filter_map(|r| {
            Some(Repo {
                full_name: r["path_with_namespace"].as_str()?.to_string(),
                https_url: r["http_url_to_repo"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                ssh_url: r["ssh_url_to_repo"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                private: r["visibility"].as_str().unwrap_or("private") != "public",
            })
        })
        .collect()
}

fn github_commits(items: &[Value]) -> Vec<Commit> {
    items
        .iter()
        .filter_map(|c| {
            let sha = c["sha"].as_str()?;
            let commit = &c["commit"];
            let author = &commit["author"];
            Some(Commit {
                id: short_id(sha),
                author: author["name"].as_str().unwrap_or_default().to_string(),
                date: date_of(author["date"].as_str().unwrap_or_default()),
                title: first_line(commit["message"].as_str().unwrap_or_default()),
            })
        })
        .collect()
}

fn gitlab_commits(items: &[Value]) -> Vec<Commit> {
    items
        .iter()
        .filter_map(|c| {
            let id = c["id"].as_str()?;
            Some(Commit {
                id: short_id(id),
                author: c["author_name"].as_str().unwrap_or_default().to_string(),
                date: date_of(c["created_at"].as_str().unwrap_or_default()),
                title: first_line(c["title"].as_str().unwrap_or_default()),
            })
        })
        .collect()
}

// -- small helpers -----------------------------------------------------------------------

fn short_id(sha: &str) -> String {
    sha.chars().take(8).collect()
}

/// The `YYYY-MM-DD` at the start of an ISO-8601 timestamp.
fn date_of(ts: &str) -> String {
    ts.get(..10).unwrap_or(ts).to_string()
}

fn first_line(message: &str) -> String {
    message
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Percent-encode a path so it can be a single path segment (GitLab takes a URL-encoded
/// `group/sub/project` as a project or group id) or a query value (a branch name). Every
/// byte outside the unreserved set is encoded, so `/` becomes `%2F`.
fn encode_path(s: &str) -> String {
    encode(s)
}

/// Percent-encode a query value (a branch name).
fn encode_component(s: &str) -> String {
    encode(s)
}

fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn github_orgs_and_repos_are_read() {
        let orgs = json!([{"login": "acme"}, {"login": "widgets"}, {"nope": true}]);
        assert_eq!(
            github_org_logins(orgs.as_array().unwrap()),
            vec!["acme".to_string(), "widgets".to_string()]
        );

        let repos = json!([{
            "full_name": "acme/site",
            "clone_url": "https://github.com/acme/site.git",
            "ssh_url": "git@github.com:acme/site.git",
            "private": true
        }]);
        let got = github_repos(repos.as_array().unwrap());
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].full_name, "acme/site");
        assert_eq!(got[0].https_url, "https://github.com/acme/site.git");
        assert_eq!(got[0].ssh_url, "git@github.com:acme/site.git");
        assert!(got[0].private);
    }

    #[test]
    fn gitlab_groups_and_repos_are_read() {
        let groups = json!([{"full_path": "acme/team", "id": 42}, {"full_path": "x"}]);
        assert_eq!(
            gitlab_groups(groups.as_array().unwrap()),
            vec![("acme/team".to_string(), 42u64)]
        );

        let repos = json!([{
            "path_with_namespace": "acme/team/api",
            "http_url_to_repo": "https://gitlab.com/acme/team/api.git",
            "ssh_url_to_repo": "git@gitlab.com:acme/team/api.git",
            "visibility": "public"
        }]);
        let got = gitlab_repos(repos.as_array().unwrap());
        assert_eq!(got[0].full_name, "acme/team/api");
        assert!(!got[0].private, "public visibility is not private");
    }

    #[test]
    fn a_404_names_what_was_missing() {
        assert_eq!(
            failure(
                "github.com",
                404,
                Some("repository acme/site with a branch dev")
            ),
            "github.com has no repository acme/site with a branch dev, or this account cannot see it."
        );
        // Without a description, and for other codes, the old messages stay.
        assert_eq!(
            failure("github.com", 404, None),
            "github.com answered HTTP 404."
        );
        assert_eq!(
            failure("github.com", 401, Some("repository acme/site")),
            "github.com rejected this token: it is wrong, expired or revoked."
        );
    }

    #[test]
    fn commits_are_summarised_for_both_hosts() {
        let gh = json!([{
            "sha": "0123456789abcdef",
            "commit": {
                "author": {"name": "Ada", "date": "2026-01-02T03:04:05Z"},
                "message": "Fix the thing\n\nlonger body"
            }
        }]);
        let c = github_commits(gh.as_array().unwrap());
        assert_eq!(c[0].id, "01234567");
        assert_eq!(c[0].author, "Ada");
        assert_eq!(c[0].date, "2026-01-02");
        assert_eq!(c[0].title, "Fix the thing");

        let gl = json!([{
            "id": "abcdef0123456789",
            "author_name": "Grace",
            "created_at": "2026-02-03T00:00:00.000+01:00",
            "title": "Add feature"
        }]);
        let c = gitlab_commits(gl.as_array().unwrap());
        assert_eq!(c[0].id, "abcdef01");
        assert_eq!(c[0].author, "Grace");
        assert_eq!(c[0].date, "2026-02-03");
        assert_eq!(c[0].title, "Add feature");
    }

    #[test]
    fn a_project_path_is_url_encoded_as_one_segment() {
        assert_eq!(encode_path("acme/team/api"), "acme%2Fteam%2Fapi");
        assert_eq!(encode_path("a.b-c_d~e"), "a.b-c_d~e");
        assert_eq!(encode_component("feature/new ui"), "feature%2Fnew%20ui");
    }
}
