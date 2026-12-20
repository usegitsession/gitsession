//! Signing in through the browser: GitHub's device flow (OAuth). gitsession shows a short
//! code, the user approves it on github.com/login/device, and GitHub gives gitsession a
//! token: nothing to copy or paste.
//!
//! It needs the client ID of an OAuth App with "Device Flow" turned on (a client ID is not
//! a secret). See [`client_id`].

use std::time::{Duration, Instant};

/// The OAuth App this build signs in with, if one was set when it was built
/// (`GITSESSION_GITHUB_CLIENT_ID=... cargo build`).
const BUILT_IN_CLIENT_ID: Option<&str> = option_env!("GITSESSION_GITHUB_CLIENT_ID");

/// What a browser sign-in token may do: push and pull (repo), change GitHub Actions files
/// (workflow), and read who the user is (read:user, user:email).
pub const SCOPES: &str = "repo workflow read:user user:email";

/// The client ID to use: given on the command line, else `GITSESSION_GITHUB_CLIENT_ID`,
/// else the one this build has.
pub fn client_id(given: Option<String>) -> Option<String> {
    given
        .or_else(|| std::env::var("GITSESSION_GITHUB_CLIENT_ID").ok())
        .or_else(|| BUILT_IN_CLIENT_ID.map(str::to_string))
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
}

/// GitHub's answer to the start of a sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCode {
    pub device_code: String,
    /// The code the user types on the page.
    pub user_code: String,
    /// The page: https://github.com/login/device.
    pub verification_uri: String,
    pub interval: Duration,
    pub expires_in: Duration,
}

fn post(url: &str, form: &[(&str, &str)]) -> Result<serde_json::Value, String> {
    let mut resp = ureq::post(url)
        .config()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .header("Accept", "application/json")
        .header("User-Agent", "gitsession")
        .send_form(form.iter().copied())
        .map_err(|e| format!("Could not reach {url}: {e}"))?;
    let status = resp.status().as_u16();
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    let json: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    if status >= 400 && json.get("error").is_none() {
        return Err(format!("{url} answered HTTP {status}."));
    }
    Ok(json)
}

fn text(v: &serde_json::Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

fn refusal(v: &serde_json::Value) -> String {
    match v["error"].as_str().unwrap_or_default() {
        "incorrect_client_credentials" => {
            "GitHub doesn't know this OAuth App's client ID.".into()
        }
        "device_flow_disabled" => {
            "This OAuth App doesn't allow browser sign-in: turn on \"Enable Device Flow\" in its settings."
                .into()
        }
        "access_denied" => "The sign-in was declined on GitHub.".into(),
        "expired_token" => "The code expired before it was approved: run gitsession login browser again.".into(),
        other => {
            let said = text(v, "error_description");
            if said.is_empty() { format!("GitHub refused: {other}.") } else { said }
        }
    }
}

/// Starts a sign-in. `base` is `https://github.com`.
pub fn start(base: &str, client_id: &str, scopes: &str) -> Result<DeviceCode, String> {
    let v = post(
        &format!("{base}/login/device/code"),
        &[("client_id", client_id), ("scope", scopes)],
    )?;
    if v.get("error").is_some() {
        return Err(refusal(&v));
    }
    let secs = |k: &str, default: u64| Duration::from_secs(v[k].as_u64().unwrap_or(default));
    let code = DeviceCode {
        device_code: text(&v, "device_code"),
        user_code: text(&v, "user_code"),
        verification_uri: text(&v, "verification_uri"),
        interval: secs("interval", 5),
        expires_in: secs("expires_in", 900),
    };
    if code.device_code.is_empty() || code.user_code.is_empty() {
        return Err("Unexpected answer from GitHub.".into());
    }
    Ok(code)
}

/// Waits for the user to approve the code, asking GitHub every `interval` (as GitHub asks),
/// and gives the token. `sleep` is how it waits (tests don't).
pub fn wait(
    base: &str,
    client_id: &str,
    code: &DeviceCode,
    sleep: impl Fn(Duration),
) -> Result<String, String> {
    let started = Instant::now();
    let mut interval = code.interval;
    loop {
        if started.elapsed() > code.expires_in {
            return Err(refusal(&serde_json::json!({"error": "expired_token"})));
        }
        sleep(interval);
        let v = post(
            &format!("{base}/login/oauth/access_token"),
            &[
                ("client_id", client_id),
                ("device_code", &code.device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ],
        )?;
        if let Some(token) = v["access_token"].as_str().filter(|t| !t.is_empty()) {
            return Ok(token.to_string());
        }
        match v["error"].as_str() {
            Some("authorization_pending") => {}
            // GitHub asks to wait longer between questions.
            Some("slow_down") => {
                interval = v["interval"]
                    .as_u64()
                    .map(Duration::from_secs)
                    .unwrap_or(interval + Duration::from_secs(5));
            }
            _ => return Err(refusal(&v)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// A stand-in for github.com: answers each request with the next of `answers`, and
    /// keeps the requests' bodies.
    fn fake_github(answers: Vec<&'static str>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for answer in answers {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                log.lock().unwrap().push(format!(
                    "{} {}",
                    first.split_whitespace().nth(1).unwrap_or_default(),
                    String::from_utf8_lossy(&body)
                ));
                let mut stream = reader.into_inner();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                )
                .unwrap();
            }
        });
        (base, seen)
    }

    #[test]
    fn the_token_comes_once_the_code_is_approved() {
        let (base, seen) = fake_github(vec![
            r#"{"device_code":"dev123","user_code":"WDJB-MJHT","verification_uri":"https://github.com/login/device","expires_in":900,"interval":5}"#,
            r#"{"error":"authorization_pending"}"#,
            r#"{"error":"slow_down","interval":10}"#,
            r#"{"access_token":"gho_fromthebrowser","token_type":"bearer","scope":"repo"}"#,
        ]);
        let code = start(&base, "Iv1.client", SCOPES).unwrap();
        assert_eq!(code.user_code, "WDJB-MJHT");
        assert_eq!(code.interval, Duration::from_secs(5));
        let waits = Mutex::new(Vec::new());
        let token = wait(&base, "Iv1.client", &code, |d| {
            waits.lock().unwrap().push(d.as_secs())
        })
        .unwrap();
        assert_eq!(token, "gho_fromthebrowser");
        assert_eq!(
            *waits.lock().unwrap(),
            [5, 5, 10],
            "slows down when GitHub asks"
        );
        let seen = seen.lock().unwrap();
        assert!(
            seen[0].starts_with("/login/device/code ") && seen[0].contains("client_id=Iv1.client"),
            "{seen:?}"
        );
        assert!(seen[0].contains("scope=repo+workflow"), "{seen:?}");
        assert!(
            seen[3].contains("device_code=dev123") && seen[3].contains("grant_type=urn"),
            "{seen:?}"
        );
    }

    #[test]
    fn a_declined_sign_in_says_so() {
        let (base, _) = fake_github(vec![
            r#"{"device_code":"d","user_code":"AAAA-BBBB","verification_uri":"u","expires_in":900,"interval":5}"#,
            r#"{"error":"access_denied"}"#,
        ]);
        let code = start(&base, "c", SCOPES).unwrap();
        assert!(
            wait(&base, "c", &code, |_| {})
                .unwrap_err()
                .contains("declined")
        );
    }

    #[test]
    fn an_app_without_device_flow_is_explained() {
        let (base, _) = fake_github(vec![r#"{"error":"device_flow_disabled"}"#]);
        assert!(
            start(&base, "c", SCOPES)
                .unwrap_err()
                .contains("Enable Device Flow")
        );
    }

    #[test]
    fn the_client_id_given_wins() {
        assert_eq!(
            client_id(Some(" Iv1.abc ".into())).as_deref(),
            Some("Iv1.abc")
        );
    }
}
