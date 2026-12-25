//! Checks a token with its host, and reads who it belongs to (GitHub and GitLab).

use std::time::Duration;

/// Who a token belongs to. `name` and `email` are empty when the host doesn't say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profile {
    pub username: String,
    pub name: String,
    pub email: String,
}

/// Whether gitsession knows how to check tokens for `host`.
pub fn can_check(host: &str) -> bool {
    host == "github.com" || host.contains("gitlab")
}

pub fn check(host: &str, token: &str) -> Result<Profile, String> {
    if host == "github.com" {
        github(token)
    } else if host.contains("gitlab") {
        gitlab(host, token)
    } else {
        Err(format!("gitsession can't check tokens for {host}."))
    }
}

pub(crate) fn get(url: &str, header: (&str, &str)) -> Result<(u16, serde_json::Value), String> {
    let mut resp = ureq::get(url)
        .config()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .header(header.0, header.1)
        .header("Accept", "application/json")
        .header("User-Agent", "gitsession")
        .call()
        .map_err(|e| format!("Could not reach {url}: {e}"))?;
    let status = resp.status().as_u16();
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    Ok((status, serde_json::from_str(&body).unwrap_or_default()))
}

pub(crate) fn refused(host: &str, status: u16) -> String {
    match status {
        401 => format!("{host} rejected this token: it is wrong, expired or revoked."),
        403 => format!("{host} refused this token (rate limit or missing scope)."),
        _ => format!("{host} answered HTTP {status}."),
    }
}

fn github(token: &str) -> Result<Profile, String> {
    let auth = format!("Bearer {token}");
    let (status, user) = get("https://api.github.com/user", ("Authorization", &auth))?;
    if status != 200 {
        return Err(refused("GitHub", status));
    }
    let username = user["login"]
        .as_str()
        .ok_or("Unexpected answer from GitHub.")?
        .to_string();
    let name = user["name"].as_str().unwrap_or_default().to_string();
    let mut email = user["email"].as_str().unwrap_or_default().to_string();
    if email.is_empty() {
        // The primary address, when the token may read it (user:email scope).
        if let Ok((200, emails)) = get(
            "https://api.github.com/user/emails",
            ("Authorization", &auth),
        ) {
            email = emails
                .as_array()
                .into_iter()
                .flatten()
                .find(|e| e["primary"].as_bool() == Some(true))
                .and_then(|e| e["email"].as_str())
                .unwrap_or_default()
                .to_string();
        }
    }
    if email.is_empty()
        && let Some(id) = user["id"].as_u64()
    {
        // GitHub's private address, which links commits to the account without showing an email.
        email = format!("{id}+{username}@users.noreply.github.com");
    }
    Ok(Profile {
        username,
        name,
        email,
    })
}

fn gitlab(host: &str, token: &str) -> Result<Profile, String> {
    let (status, user) = get(
        &format!("https://{host}/api/v4/user"),
        ("PRIVATE-TOKEN", token),
    )?;
    if status != 200 {
        return Err(refused(host, status));
    }
    let username = user["username"]
        .as_str()
        .ok_or_else(|| format!("Unexpected answer from {host}."))?
        .to_string();
    let field = |k: &str| user[k].as_str().unwrap_or_default().to_string();
    let email = [field("commit_email"), field("public_email"), field("email")]
        .into_iter()
        .find(|e| !e.is_empty())
        .unwrap_or_default();
    Ok(Profile {
        username,
        name: field("name"),
        email,
    })
}
